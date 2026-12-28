// User-initiated, window-only preview. Apple owns the connection and all input.
// All mutable state is accessed on the main queue, including teardown.
#import <AppKit/AppKit.h>
#import <CoreVideo/CoreVideo.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <math.h>

static NSString *const appPath = @"/System/Applications/iPhone Mirroring.app";
static NSString *const appID = @"com.apple.ScreenContinuity";
// Shared with iphone_mirroring.rs. Capturing describes a window, not the paired device.
enum { Finding, Permission, Waiting, Capturing, Interrupted, Unavailable, Picking, Busy, WrongWindow };

bool po_iphone_available(void) {
    if (![NSThread isMainThread]) return false;
    if (@available(macOS 15.0, *)) {
        return [[NSBundle bundleWithPath:appPath].bundleIdentifier isEqualToString:appID];
    }
    return false;
}

void po_iphone_activate(void) {
    if (!po_iphone_available()) return;
    NSWorkspaceOpenConfiguration *config = NSWorkspaceOpenConfiguration.configuration;
    config.activates = YES;
    [NSWorkspace.sharedWorkspace openApplicationAtURL:[NSURL fileURLWithPath:appPath]
        configuration:config completionHandler:nil];
}

void po_iphone_authorize(void) {
    if (!po_iphone_available()) return;
    if (!CGPreflightScreenCaptureAccess() && !CGRequestScreenCaptureAccess()) {
        [NSWorkspace.sharedWorkspace openURL:[NSURL URLWithString:
            @"x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"]];
    }
}

// Restrict automatic discovery to a single large, on-screen window owned by
// the exact system process. A title, a display, or a user-supplied ID is never a source.
API_AVAILABLE(macos(15.0))
static BOOL eligibleWindow(SCWindow *window, pid_t pid) {
    return pid > 0 && window.windowID != kCGNullWindowID &&
           window.owningApplication.processID == pid &&
           [window.owningApplication.bundleIdentifier isEqualToString:appID] &&
           window.onScreen && window.windowLayer == 0 &&
           isfinite(window.frame.size.width) && isfinite(window.frame.size.height) &&
           MIN(window.frame.size.width, window.frame.size.height) >= 180 &&
           MAX(window.frame.size.width, window.frame.size.height) >= 360;
}

// ScreenCaptureKit describes the source in points. Keep the same aspect
// ratio at the source display scale, bounded and even for two-plane NV12.
static CGSize captureSize(CGSize points, CGFloat scale) {
    if (!isfinite(points.width) || !isfinite(points.height) ||
        points.width <= 0 || points.height <= 0 || !isfinite(scale) || scale <= 0)
        return CGSizeZero;
    scale = MIN(MIN(2, MAX(1, scale)), 2048. / MAX(points.width, points.height));
    return CGSizeMake(2 * ceil(MIN(1024., points.width * scale / 2)),
                      2 * ceil(MIN(1024., points.height * scale / 2)));
}

API_AVAILABLE(macos(15.0))
static SCStreamConfiguration *configuration(CGSize size) {
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    config.width = size.width;
    config.height = size.height;
    config.minimumFrameInterval = CMTimeMake(1, 30);
    config.queueDepth = 4;
    config.showsCursor = NO;
    config.capturesAudio = NO;
    config.captureMicrophone = NO;
    config.includeChildWindows = NO;
    config.preservesAspectRatio = YES;
    config.ignoreShadowsSingleWindow = YES;
    config.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
    return config;
}

API_AVAILABLE(macos(15.0))
static CGSize sourceSize(NSDictionary *info) {
    id value = info[SCStreamFrameInfoScreenRect];
    NSNumber *scale = info[SCStreamFrameInfoScaleFactor];
    if (![value isKindOfClass:NSDictionary.class] || ![scale isKindOfClass:NSNumber.class])
        return CGSizeZero;
    CGRect rect;
    if (!CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)value, &rect))
        return CGSizeZero;
    return captureSize(rect.size, scale.doubleValue);
}

API_AVAILABLE(macos(15.0))
@interface POPhoneWindow : NSObject <SCStreamOutput, SCStreamDelegate, SCContentSharingPickerObserver>
@property(nonatomic) NSInteger state;
@property(nonatomic, strong) NSRunningApplication *app;
@property(nonatomic, strong) SCStream *stream;
@property(nonatomic) CVPixelBufferRef pending;
@property(nonatomic) BOOL closed;
@property(nonatomic) CGSize outputSize;
@property(nonatomic) CGSize requestedSize;
@property(nonatomic) BOOL resizeScheduled;
@property(nonatomic) BOOL usesPicker;
@property(nonatomic) NSUInteger attempts;
@property(nonatomic, strong) SCContentSharingPickerConfiguration *previousConfig;
@property(nonatomic) BOOL previousActive;
@end

// SCContentSharingPicker is process-scoped. One PuppyOne window may preview
// the system mirror at a time. Closing it releases the slot synchronously.
static __weak POPhoneWindow *owner API_AVAILABLE(macos(15.0));

@implementation POPhoneWindow
- (void)clear {
    if (_pending) CVPixelBufferRelease(_pending);
    _pending = NULL;
}

- (void)stop:(NSInteger)state {
    _closed = YES;
    SCStream *old = _stream;
    _stream = nil;
    [self clear];
    _state = state;
    [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:self];
    if (_usesPicker) {
        SCContentSharingPicker *picker = SCContentSharingPicker.sharedPicker;
        [picker removeObserver:self];
        picker.defaultConfiguration = _previousConfig;
        picker.active = _previousActive;
        _usesPicker = NO;
    }
    if (owner == self) owner = nil;
    [old stopCaptureWithCompletionHandler:nil];
}

- (void)pause:(NSNotification *)notification {
    if (!_closed) [self stop:Interrupted];
}

- (void)endStream:(SCStream *)stream {
    if (![NSThread isMainThread]) {
        dispatch_async(dispatch_get_main_queue(), ^{ [self endStream:stream]; });
        return;
    }
    if (stream && _stream == stream) [self stop:Interrupted];
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    [self endStream:stream];
}

- (void)streamDidBecomeInactive:(SCStream *)stream {
    // The app may stay open after its last shared window closes.
    [self endStream:stream];
}

// Rotation, moving between displays, and changing the Apple window size can
// all change its native dimensions. Coalesce events, never switch the filter.
- (void)followSize:(CGSize)size {
    if (_closed || !_stream || CGSizeEqualToSize(size, CGSizeZero)) return;
    _requestedSize = size;
    if (_resizeScheduled || CGSizeEqualToSize(size, _outputSize)) return;
    _resizeScheduled = YES;
    __weak POPhoneWindow *weakSelf = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 150*NSEC_PER_MSEC),
                   dispatch_get_main_queue(), ^{
        POPhoneWindow *session = weakSelf;
        if (!session || session.closed) return;
        CGSize target = session.requestedSize;
        if (CGSizeEqualToSize(target, session.outputSize)) {
            session.resizeScheduled = NO;
            return;
        }
        SCStream *stream = session.stream;
        [stream updateConfiguration:configuration(target) completionHandler:^(NSError *error) {
            dispatch_async(dispatch_get_main_queue(), ^{
                POPhoneWindow *current = weakSelf;
                if (!current || current.closed || current.stream != stream) return;
                if (error) { [current stop:Interrupted]; return; }
                current.outputSize = target;
                current.resizeScheduled = NO;
                [current followSize:current.requestedSize];
            });
        }];
    });
}

- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample
        ofType:(SCStreamOutputType)type {
    if (!stream || stream != _stream || _closed || type != SCStreamOutputTypeScreen) return;
    NSArray *attachments = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample, false);
    NSNumber *status = attachments.firstObject[SCStreamFrameInfoStatus];
    if (status && (status.integerValue == SCFrameStatusIdle ||
                   status.integerValue == SCFrameStatusStarted)) return;
    CVPixelBufferRef pixels = CMSampleBufferGetImageBuffer(sample);
    if (!status || status.integerValue != SCFrameStatusComplete || !pixels ||
        !CMSampleBufferIsValid(sample) || !CMSampleBufferDataIsReady(sample) ||
        CVPixelBufferGetPixelFormatType(pixels) != kCVPixelFormatType_420YpCbCr8BiPlanarFullRange) {
        // Invalidate the stream immediately. A late complete frame must not
        // repopulate a locked, suspended or already dismissed preview.
        [self stop:Interrupted];
        return;
    }
    [self followSize:sourceSize(attachments.firstObject)];
    [self clear];
    _pending = CVPixelBufferRetain(pixels);
    _state = Capturing;
}

- (void)capture:(SCContentFilter *)filter window:(SCWindow *)window {
    if (_closed || _stream || _app.terminated || !eligibleWindow(window, _app.processIdentifier)) {
        [self stop:WrongWindow];
        return;
    }
    _state = Finding;
    _outputSize = captureSize(window.frame.size, filter.pointPixelScale);
    if (CGSizeEqualToSize(_outputSize, CGSizeZero)) {
        [self stop:Unavailable];
        return;
    }
    SCStreamConfiguration *config = configuration(_outputSize);
    SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:config delegate:self];
    if (![stream addStreamOutput:self type:SCStreamOutputTypeScreen
              sampleHandlerQueue:dispatch_get_main_queue() error:nil]) {
        [self stop:Unavailable];
        return;
    }
    _stream = stream;
    [stream startCaptureWithCompletionHandler:^(NSError *error) {
        if (error) dispatch_async(dispatch_get_main_queue(), ^{
            if (self.stream == stream) [self stop:Interrupted];
        });
    }];
    __weak POPhoneWindow *weakSelf = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 6*NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        POPhoneWindow *session = weakSelf;
        if (session && session.state == Finding) [session stop:Interrupted];
    });
}

- (void)findWindow {
    if (_closed) return;
    if (_app.terminated) { [self stop:Interrupted]; return; }
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
        completionHandler:^(SCShareableContent *content, NSError *error) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (self.closed) return;
            if (error) {
                [self stop:CGPreflightScreenCaptureAccess() ? Unavailable : Permission];
                return;
            }
            SCWindow *candidate = nil;
            for (SCWindow *w in content.windows) {
                if (!eligibleWindow(w, self.app.processIdentifier)) continue;
                if (candidate) { [self stop:Waiting]; return; }
                candidate = w;
            }
            if (candidate) {
                [self capture:[[SCContentFilter alloc] initWithDesktopIndependentWindow:candidate]
                       window:candidate];
                return;
            }
            if (++self.attempts >= 12) { [self stop:Waiting]; return; }
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC/2),
                           dispatch_get_main_queue(), ^{ [self findWindow]; });
        });
    }];
}

- (void)contentSharingPicker:(SCContentSharingPicker *)picker
         didUpdateWithFilter:(SCContentFilter *)filter forStream:(SCStream *)stream {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self.closed || !self.usesPicker) return;
        // Never allow a running stream to switch to a different source.
        if (@available(macOS 15.2, *)) {
            if (!stream && self.state == Picking && filter.style == SCShareableContentStyleWindow &&
                filter.includedWindows.count == 1) {
                [self capture:filter window:filter.includedWindows.firstObject];
                return;
            }
        }
        [self stop:WrongWindow];
    });
}

- (void)contentSharingPicker:(SCContentSharingPicker *)picker didCancelForStream:(SCStream *)stream {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!self.closed && self.state == Picking) [self stop:Waiting];
    });
}

- (void)contentSharingPickerStartDidFailWithError:(NSError *)error {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!self.closed && self.state == Picking) [self stop:Unavailable];
    });
}

- (void)start {
    if (owner) { [self stop:Busy]; return; }
    owner = self;
    for (NSRunningApplication *app in [NSRunningApplication runningApplicationsWithBundleIdentifier:appID]) {
        if (app.terminated || ![app.bundleURL.path isEqualToString:appPath]) continue;
        if (_app) { [self stop:Waiting]; return; }
        _app = app;
    }
    if (!_app) { [self stop:Waiting]; return; }
    for (NSNotificationName name in @[NSWorkspaceWillSleepNotification,
                                       NSWorkspaceScreensDidSleepNotification,
                                       NSWorkspaceSessionDidResignActiveNotification]) {
        [NSWorkspace.sharedWorkspace.notificationCenter addObserver:self
                selector:@selector(pause:) name:name object:nil];
    }
    if (CGPreflightScreenCaptureAccess()) {
        __weak POPhoneWindow *weakSelf = self;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 8*NSEC_PER_SEC),
                       dispatch_get_main_queue(), ^{
            POPhoneWindow *session = weakSelf;
            if (session && !session.closed && !session.stream) [session stop:Waiting];
        });
        [self findWindow];
        return;
    }
    if (@available(macOS 15.2, *)) {
        // Prefer a one-window system grant over requesting all-screen access.
        // 15.2 added the includedWindows property needed to verify the choice.
        _state = Picking;
        _usesPicker = YES;
        SCContentSharingPicker *picker = SCContentSharingPicker.sharedPicker;
        _previousConfig = picker.defaultConfiguration;
        _previousActive = picker.active;
        SCContentSharingPickerConfiguration *config = [SCContentSharingPickerConfiguration new];
        config.allowedPickerModes = SCContentSharingPickerModeSingleWindow;
        config.allowsChangingSelectedContent = NO;
        picker.defaultConfiguration = config;
        [picker addObserver:self];
        picker.active = YES;
        [picker presentPickerUsingContentStyle:SCShareableContentStyleWindow];
    } else {
        [self stop:Permission];
    }
}
@end

void *po_iphone_start(void) {
    if (!po_iphone_available()) return NULL;
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *session = [POPhoneWindow new];
        [session start];
        return (__bridge_retained void *)session;
    }
    return NULL;
}

CVPixelBufferRef po_iphone_poll(void *session, int *state) {
    *state = Unavailable;
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *s = (__bridge POPhoneWindow *)session;
        if (!s) return NULL;
        if (!s.closed && (s.app.terminated || s.app.hidden)) [s stop:Interrupted];
        *state = (int)s.state;
        CVPixelBufferRef frame = s.pending;
        s.pending = NULL; // transfer exactly one retained buffer to GPUI
        return frame;
    }
    return NULL;
}

void po_iphone_stop(void *session) {
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *s = (__bridge_transfer POPhoneWindow *)session;
        if (!s.closed) [s stop:Interrupted];
    }
}
