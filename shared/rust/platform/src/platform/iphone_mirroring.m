// User-initiated, window-only preview. Only user gestures can address the captured Apple window.
// All mutable state is accessed on the main queue, including teardown.
#import <AppKit/AppKit.h>
#import <CoreVideo/CoreVideo.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <math.h>
#import "iphone_mirroring/input.h"
#import "iphone_mirroring/navigation.h"

static NSString *const appPath = @"/System/Applications/iPhone Mirroring.app";
static NSString *const appID = @"com.apple.ScreenContinuity";
// Shared with iphone_mirroring.rs. Capturing describes a window, not the paired device.
enum { Finding, Permission, Waiting, Capturing, Interrupted, Unavailable, Opening, Busy, Ambiguous };

bool po_iphone_available(void) {
    if (![NSThread isMainThread]) return false;
    if (@available(macOS 15.0, *)) {
        return [[NSBundle bundleWithPath:appPath].bundleIdentifier isEqualToString:appID];
    }
    return false;
}

static void openMirror(void (^completion)(NSRunningApplication *, NSError *)) {
    NSWorkspaceOpenConfiguration *config = NSWorkspaceOpenConfiguration.configuration;
    config.activates = NO;
    config.createsNewApplicationInstance = NO;
    [NSWorkspace.sharedWorkspace openApplicationAtURL:[NSURL fileURLWithPath:appPath]
        configuration:config completionHandler:completion];
}

// This is the same non-interactive check used by the preview. It must
// neither request permission nor enumerate any windows.
bool po_iphone_has_access(void) {
    return CGPreflightScreenCaptureAccess();
}

void po_iphone_open_settings(void) {
    if (po_iphone_available() && !po_iphone_has_access()) {
        [NSWorkspace.sharedWorkspace openURL:[NSURL URLWithString:
            @"x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"]];
    }
}

static BOOL systemMirror(NSRunningApplication *app) {
    return app && !app.terminated && app.processIdentifier > 0 &&
           [app.bundleIdentifier isEqualToString:appID] &&
           [app.bundleURL.path isEqualToString:appPath];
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
    scale = MIN(MIN(4, MAX(1, scale)), 4096. / MAX(points.width, points.height));
    return CGSizeMake(2 * ceil(MIN(2048., points.width * scale / 2)),
                      2 * ceil(MIN(2048., points.height * scale / 2)));
}

API_AVAILABLE(macos(15.0))
static SCStreamConfiguration *configuration(CGSize size) {
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    config.width = size.width;
    config.height = size.height;
    config.minimumFrameInterval = CMTimeMake(1, 60);
    config.queueDepth = 3;
    config.captureResolution = SCCaptureResolutionBest;
    config.ignoreGlobalClipSingleWindow = YES;
    // Match GPUI's full-range NV12 Metal shader.
    config.colorMatrix = kCGDisplayStreamYCbCrMatrix_ITU_R_601_4;
    config.colorSpaceName = kCGColorSpaceSRGB;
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
@interface POPhoneWindow : NSObject <SCStreamOutput, SCStreamDelegate>
@property(nonatomic) NSInteger state;
@property(nonatomic, strong) NSRunningApplication *app;
@property(nonatomic, strong) SCStream *stream;
@property(nonatomic) CVPixelBufferRef pending;
@property(nonatomic) BOOL closed;
@property(nonatomic) CGWindowID windowID;
@property(nonatomic) CGSize windowSize;
@property(nonatomic) uint64_t generation;
@property(nonatomic) short eventNumber;
@property(nonatomic, copy) void (^pendingRelease)(void);
@property(nonatomic, copy) void (^pendingScrollEnd)(void);
@property(nonatomic) uint64_t scrollNumber;
@property(nonatomic) CGPoint scrollRemainder;
@property(nonatomic) BOOL inputFailed;
@property(nonatomic, strong) POMirrorSwipes *swipes;
@property(nonatomic) CGSize outputSize;
@property(nonatomic) CGSize requestedSize;
@property(nonatomic) BOOL resizeScheduled;
@property(nonatomic) BOOL requestedAccess;
@property(nonatomic) BOOL requestedOpen;
@property(nonatomic) BOOL looking;
@property(nonatomic) NSUInteger attempts;
@property(nonatomic) NSTimeInterval deadline;
@property(nonatomic) NSTimeInterval replacementDeadline;
@property(nonatomic) NSUInteger replacements;
- (BOOL)hasAccess;
- (void)advance;
@end

// The Apple mirror is shared by this process. Release the slot synchronously
// as soon as the drawer closes, including during permission or launch.
static __weak POPhoneWindow *owner API_AVAILABLE(macos(15.0));

// The OS prompt belongs to the app, not to one drawer. Closing, reopening
// or switching workspaces while macOS awaits consent must not ask again.
// Only consume the prompt when it runs, never on a cancelled connection.
static BOOL promptedForScreenAccess;
static BOOL promptedForControl;
static NSString *const screenPrompt = @"PuppyOneMirrorScreenPromptSeen";
static NSString *const controlPrompt = @"PuppyOneMirrorControlPromptSeen";
enum { InputSent, InputPermission, InputStale, InputPreview, NavigationUnavailable };

@implementation POPhoneWindow
// Input is addressed to the very same Apple window as the last delivered
// frame. Never activate an app, move the system cursor or post to a global tap.
// Remember prompts, never grants. The OS remains authoritative for every
// connection, including after revocation and a new application process.
- (BOOL)hasPrompted:(NSString *)key {
    return [NSUserDefaults.standardUserDefaults boolForKey:key];
}
- (void)rememberPrompt:(NSString *)key {
    [NSUserDefaults.standardUserDefaults setBool:YES forKey:key];
}
- (BOOL)canSend { return CGPreflightPostEventAccess(); }
- (void)requestControl { CGRequestPostEventAccess(); }

- (CGRect)currentBounds {
    NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(
        kCGWindowListOptionIncludingWindow, _windowID));
    NSDictionary *info = list.firstObject;
    CGRect rect;
    if (list.count != 1 ||
        [info[(id)kCGWindowNumber] unsignedIntValue] != _windowID ||
        [info[(id)kCGWindowOwnerPID] intValue] != _app.processIdentifier ||
        ![info[(id)kCGWindowIsOnscreen] boolValue] ||
        [info[(id)kCGWindowLayer] integerValue] != 0 ||
        !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)info[(id)kCGWindowBounds], &rect))
        return CGRectZero;
    return rect;
}

- (BOOL)inputAvailable {
    return !_inputFailed && mirrorAPI() != NULL;
}

- (BOOL)postButton:(POMirrorButton)button {
    return postMirrorButton(_app.processIdentifier, button);
}

- (void)sendEvent:(CGEventRef)event {
    CGEventPostToPid(_app.processIdentifier, event);
}

- (int)checkTarget:(uint64_t)generation bounds:(CGRect *)outBounds {
    if (self != owner || _closed || _state != Capturing || !_stream ||
        !generation || generation != _generation || !_windowID || _resizeScheduled ||
        !systemMirror(_app) || _app.hidden || ![self hasAccess]) return InputStale;
    if (![self canSend]) return InputPermission;
    if (![self inputAvailable]) return InputPreview;
    CGRect bounds = [self currentBounds];
    CGFloat w = bounds.size.width, h = bounds.size.height;
    if (CGRectIsEmpty(bounds) || !isfinite(w) || !isfinite(h) ||
        !isfinite(bounds.origin.x) || !isfinite(bounds.origin.y) ||
        fabs(_windowSize.width - w) > 1 || fabs(_windowSize.height - h) > 1) return InputStale;
    *outBounds = bounds;
    return InputSent;
}

// Do not block the GPUI event loop or send an old release to a replacement
// window. A second gesture ends the prior press before starting its own.
- (void)releasePress {
    void (^finish)(void) = _pendingRelease;
    _pendingRelease = nil;
    if (finish) finish();
}

- (int)tap:(CGPoint)local bounds:(CGRect)bounds count:(int)count duration:(uint32_t)milliseconds {
    uint64_t generation = _generation;
    CGWindowID window = _windowID;
    pid_t pid = _app.processIdentifier;
    __weak SCStream *source = _stream;
    _eventNumber = _eventNumber == SHRT_MAX ? 1 : _eventNumber + 1;
    int16_t number = _eventNumber;
    if (![self postButton:makeMirrorButton(window, bounds, local, number, count, YES)]) {
        _inputFailed = YES;
        return InputPreview;
    }
    __weak POPhoneWindow *weakSelf = self;
    self.pendingRelease = ^{
        POPhoneWindow *s = weakSelf;
        CGRect live;
        if (!s || s.windowID != window || s.app.processIdentifier != pid || s.stream != source ||
            [s checkTarget:generation bounds:&live] != InputSent || !CGRectEqualToRect(live, bounds))
            return;
        if (![s postButton:makeMirrorButton(window, live, local, number, count, NO)])
            s.inputFailed = YES;
    };
    // The drawer resolves tap vs. drag on release. Keep enough separation for
    // the mirror to observe both edges, including a deliberate long press.
    int64_t delay = (int64_t)MIN(850u, MAX(50u, milliseconds)) * NSEC_PER_MSEC;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delay), dispatch_get_main_queue(), ^{
        POPhoneWindow *s = weakSelf;
        if (s && s.generation == generation && s.eventNumber == number) [s releasePress];
    });
    return InputSent;
}

- (void)endWheel {
    void (^end)(void) = _pendingScrollEnd;
    _pendingScrollEnd = nil;
    if (end) {
        _scrollRemainder = CGPointZero;
        end();
    }
}

// A wheel has no finger-lift event. Group its ticks, then explicitly lift
// on the same window. Native trackpad phases and drags pass through intact.
- (void)armWheelEnd:(CGPoint)local bounds:(CGRect)bounds {
    uint64_t number = ++_scrollNumber;
    uint64_t generation = _generation;
    CGWindowID window = _windowID;
    pid_t pid = _app.processIdentifier;
    __weak SCStream *source = _stream;
    __weak POPhoneWindow *weakSelf = self;
    self.pendingScrollEnd = ^{
        POPhoneWindow *s = weakSelf;
        CGRect live;
        if (!s || s.scrollNumber != number || s.windowID != window || s.stream != source ||
            s.app.processIdentifier != pid || [s checkTarget:generation bounds:&live] != InputSent ||
            !CGRectEqualToRect(live, bounds)) return;
        CGEventRef end = mirrorScroll(pid, window, live, local, 0, 0, kCGScrollPhaseEnded);
        if (end) {
            [s sendEvent:end];
            CFRelease(end);
        }
    };
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 90 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        POPhoneWindow *s = weakSelf;
        if (s && s.scrollNumber == number) [s endWheel];
    });
}

- (int)input:(int)phase point:(CGPoint)point delta:(CGPoint)delta generation:(uint64_t)generation
    duration:(uint32_t)milliseconds count:(int)count {
    if (!(point.x >= 0 && point.x < 1 && point.y >= 0 && point.y < 1) ||
        !isfinite(delta.x) || !isfinite(delta.y)) return InputStale;
    if (phase == 0) {
        if (count != 1 && count != 2) return InputStale;
    } else if (phase != kCGScrollPhaseBegan && phase != kCGScrollPhaseChanged &&
               phase != kCGScrollPhaseEnded && phase != kCGScrollPhaseCancelled && phase != -1) {
        return InputStale;
    }
    CGRect bounds;
    int status = [self checkTarget:generation bounds:&bounds];
    if (status != InputSent) return status;
    if (_pendingRelease) {
        [self releasePress];
        status = [self checkTarget:generation bounds:&bounds];
        if (status != InputSent) return status;
    }
    CGPoint local = CGPointMake(bounds.size.width * point.x, bounds.size.height * point.y);
    BOOL wheel = phase == -1;
    if (!wheel) [self endWheel];
    if (!phase) return [self tap:local bounds:bounds count:count duration:milliseconds];
    if (wheel) {
        if (CGPointEqualToPoint(delta, CGPointZero)) {
            [self endWheel];
            return InputSent;
        }
        phase = _pendingScrollEnd ? kCGScrollPhaseChanged : kCGScrollPhaseBegan;
    }
    if (phase == kCGScrollPhaseBegan) {
        // AppKit needs a pointer location before a new scroll sequence.
        // Both preparatory events are local to the captured window.
        CGEventRef hover = mirrorHover(_app.processIdentifier, _windowID, bounds, local);
        CGEventRef contact = mirrorScroll(_app.processIdentifier, _windowID, bounds, local,
                                          0, 0, kCGScrollPhaseMayBegin);
        if (hover && contact) {
            [self sendEvent:hover];
            [self sendEvent:contact];
        }
        if (hover) CFRelease(hover);
        if (contact) CFRelease(contact);
    }
    if (phase != kCGScrollPhaseChanged) _scrollRemainder = CGPointZero;
    int32_t dx = 0, dy = 0;
    if (phase == kCGScrollPhaseBegan || phase == kCGScrollPhaseChanged) {
        dx = mirrorScrollPixels(delta.x, bounds.size.width, &_scrollRemainder.x);
        dy = mirrorScrollPixels(delta.y, bounds.size.height, &_scrollRemainder.y);
    }
    CGEventRef scroll = mirrorScroll(_app.processIdentifier, _windowID, bounds, local, dx, dy, phase);
    if (!scroll) return InputPreview;
    [self sendEvent:scroll];
    CFRelease(scroll);
    if (wheel) [self armWheelEnd:local bounds:bounds];
    return InputSent;
}

- (int)navigate:(int)action generation:(uint64_t)generation {
    if (action < MirrorHome || action > MirrorSearch) return InputStale;
    CGRect bounds;
    int status = [self checkTarget:generation bounds:&bounds];
    if (status != InputSent) return status;
    [self releasePress];
    [self endWheel];
    if (!AXIsProcessTrusted()) return NavigationUnavailable;
    pid_t pid = _app.processIdentifier;
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    if (!app) return NavigationUnavailable;
    AXUIElementSetMessagingTimeout(app, .15f);
    id item = mirrorNavigationItem(app, action);
    BOOL matches = item && mirrorFocusedAt(app, bounds);
    CFRelease(app);
    if (!matches) return NavigationUnavailable;
    CGRect live;
    status = [self checkTarget:generation bounds:&live];
    if (status != InputSent) return status;
    if (pid != _app.processIdentifier || !CGRectEqualToRect(bounds, live)) return InputStale;
    AXUIElementRef entry = (__bridge AXUIElementRef)item;
    AXUIElementSetMessagingTimeout(entry, .25f);
    return AXUIElementPerformAction(entry, kAXPressAction) == kAXErrorSuccess
        ? InputSent : NavigationUnavailable;
}

- (void)clear {
    if (_pending) CVPixelBufferRelease(_pending);
    _pending = NULL;
}

- (void)stop:(NSInteger)state {
    _swipes = nil;
    _pendingScrollEnd = nil;
    _pendingRelease = nil;
    _closed = YES;
    SCStream *old = _stream;
    _stream = nil;
    [self clear];
    _state = state;
    [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:self];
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

- (void)windowDisappeared:(SCStream *)stream {
    if (![NSThread isMainThread]) {
        dispatch_async(dispatch_get_main_queue(), ^{ [self windowDisappeared:stream]; });
        return;
    }
    if (_closed || !stream || _stream != stream) return;
    // Apple can replace the initial setup window with the phone window.
    // Follow only the same live process, without reopening or asking for
    // access again. An explicit stream stop, user exit or sleep is terminal.
    if (!systemMirror(_app) || _app.hidden || ![self hasAccess] || _replacements >= 3) {
        [self stop:Interrupted];
        return;
    }
    _stream = nil;
    _pendingRelease = nil;
    _swipes = nil;
    _pendingScrollEnd = nil;
    [self clear];
    _resizeScheduled = NO;
    _state = Finding;
    _attempts = 0;
    _requestedOpen = YES;
    _replacements++;
    _replacementDeadline = NSProcessInfo.processInfo.systemUptime + 12.;
    [stream stopCaptureWithCompletionHandler:nil];
}

- (void)streamDidBecomeInactive:(SCStream *)stream {
    [self windowDisappeared:stream];
}

// Rotation, moving between displays, and changing the Apple window size can
// all change its native dimensions. Coalesce events, never switch the filter.
- (void)followSize:(CGSize)size {
    if (_closed || !_stream || CGSizeEqualToSize(size, CGSizeZero)) return;
    _requestedSize = size;
    if (_resizeScheduled || CGSizeEqualToSize(size, _outputSize)) return;
    _resizeScheduled = YES;
    __weak SCStream *origin = _stream;
    __weak POPhoneWindow *weakSelf = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 150*NSEC_PER_MSEC),
                   dispatch_get_main_queue(), ^{
        POPhoneWindow *session = weakSelf;
        if (!session || session.closed || !origin || session.stream != origin) return;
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
    NSDictionary *info = attachments.firstObject;
    CGSize size = sourceSize(info);
    if (!CGSizeEqualToSize(size, CGSizeZero)) {
        CGRect screen;
        if (CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)info[SCStreamFrameInfoScreenRect], &screen)
            && !CGSizeEqualToSize(_windowSize, screen.size)) {
            _pendingRelease = nil;
            _pendingScrollEnd = nil;
            _scrollRemainder = CGPointZero;
            _windowSize = screen.size;
            _generation++;
        }
        [self followSize:size];
    }
    [self clear];
    _pending = CVPixelBufferRetain(pixels);
    _state = Capturing;
}

- (void)capture:(SCContentFilter *)filter window:(SCWindow *)window {
    if (_closed) return;
    if (_stream || !systemMirror(_app) || !eligibleWindow(window, _app.processIdentifier)) {
        [self stop:Unavailable];
        return;
    }
    _state = Finding;
    _windowID = window.windowID;
    _scrollRemainder = CGPointZero;
    _windowSize = window.frame.size;
    _generation++;
    _eventNumber = 1;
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
    _replacementDeadline = 0;
    [stream startCaptureWithCompletionHandler:^(NSError *error) {
        if (error) dispatch_async(dispatch_get_main_queue(), ^{
            if (self.stream == stream) [self stop:Interrupted];
        });
    }];
    __weak POPhoneWindow *weakSelf = self;
    __weak SCStream *origin = stream;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 6*NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        POPhoneWindow *session = weakSelf;
        if (session && origin && session.stream == origin && session.state == Finding)
            [session stop:Interrupted];
    });
}

// These narrow system calls also let the delegate tests exercise the
// production state machine without invoking TCC or opening another app.
- (BOOL)hasAccess { return po_iphone_has_access(); }
- (void)requestAccess { CGRequestScreenCaptureAccess(); }
- (NSArray<NSRunningApplication *> *)runningMirrors {
    return [NSRunningApplication runningApplicationsWithBundleIdentifier:appID];
}

- (void)didOpen:(NSRunningApplication *)app {
    if (_closed || _state != Opening) return;
    if (!systemMirror(app) || (_app && app.processIdentifier != _app.processIdentifier)) {
        [self stop:Unavailable];
        return;
    }
    _app = app;
    if (app.hidden) [app unhide];
    _state = Finding;
    _attempts = 0;
    [self advance];
}

- (void)launch {
    __weak POPhoneWindow *weakSelf = self;
    openMirror(^(NSRunningApplication *app, NSError *error) {
        dispatch_async(dispatch_get_main_queue(), ^{ [weakSelf didOpen:error ? nil : app]; });
    });
}

- (void)openOnce {
    if (_closed || _requestedOpen) return;
    _requestedOpen = YES;
    _state = Opening;
    _deadline = NSProcessInfo.processInfo.systemUptime + 15.;
    [self launch];
}

- (void)streamWindow:(SCWindow *)window {
    [self capture:[[SCContentFilter alloc] initWithDesktopIndependentWindow:window] window:window];
}

- (void)didFind:(NSArray<SCWindow *> *)windows error:(NSError *)error {
    if (_closed || !_looking || _stream) return;
    _looking = NO;
    if (!systemMirror(_app) || (_replacementDeadline &&
            (NSProcessInfo.processInfo.systemUptime >= _replacementDeadline ||
             _app.hidden || ![self hasAccess]))) { [self stop:Interrupted]; return; }
    if (error) {
        if (![self hasAccess]) {
            _state = Permission;
            _requestedAccess = YES;
        } else {
            [self stop:Unavailable];
        }
        return;
    }
    SCWindow *candidate = nil;
    for (SCWindow *window in windows) {
        if (!eligibleWindow(window, _app.processIdentifier)) continue;
        // A sheet or second large Apple window can be transient. Wait for
        // one unambiguous source, without asking the user to pick a window.
        if (candidate) { _state = Ambiguous; return; }
        candidate = window;
    }
    if (candidate) { [self streamWindow:candidate]; return; }
    // A running app may have no open window. Send it one reopen request.
    if (!_requestedOpen && _attempts >= 2) { [self openOnce]; return; }
    _state = _attempts >= 8 ? Waiting : Finding;
}

- (void)findWindow {
    __weak POPhoneWindow *weakSelf = self;
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
        completionHandler:^(SCShareableContent *content, NSError *error) {
        dispatch_async(dispatch_get_main_queue(), ^{
            [weakSelf didFind:content.windows error:error];
        });
    }];
}

// Called only while the user is looking at the phone. Permission changes,
// launch, new windows and transient ambiguity all resume the same request.
// No overlapping discovery or automatic restart after a stopped stream.
- (void)advance {
    if (_closed) return;
    if (_stream) {
        if (_app.terminated || _app.hidden) [self stop:Interrupted];
        return;
    }
    if (_app.terminated || (_replacementDeadline &&
            (_app.hidden || NSProcessInfo.processInfo.systemUptime >= _replacementDeadline))) {
        [self stop:Interrupted];
        return;
    }
    if (_state == Opening || _looking) {
        if (NSProcessInfo.processInfo.systemUptime >= _deadline) [self stop:Unavailable];
        return;
    }
    if (![self hasAccess]) {
        if (_replacementDeadline) { [self stop:Interrupted]; return; }
        _state = Permission;
        // Finish control setup before the step that can require a relaunch.
        if (![self canSend]) return;
        if (!_requestedAccess && !promptedForScreenAccess && ![self hasPrompted:screenPrompt]) {
            _requestedAccess = YES;
            // Run the system prompt outside the GPUI event handler. Only an
            // explicit click to connect can reach this code.
            __weak POPhoneWindow *weakSelf = self;
            dispatch_async(dispatch_get_main_queue(), ^{
                POPhoneWindow *session = weakSelf;
                if (session && !session.closed && session.state == Permission &&
                    !promptedForScreenAccess && [session canSend] && ![session hasAccess]) {
                    promptedForScreenAccess = YES;
                    [session rememberPrompt:screenPrompt];
                    [session requestAccess];
                }
            });
        }
        return;
    }
    if (!_requestedAccess) {
        _requestedAccess = YES;
        if (![self hasPrompted:screenPrompt]) [self rememberPrompt:screenPrompt];
    }
    if (!_app) {
        for (NSRunningApplication *app in [self runningMirrors]) {
            if (!systemMirror(app)) continue;
            if (_app) { _app = nil; _state = Ambiguous; return; }
            _app = app;
        }
        if (!_app || _app.hidden) { [self openOnce]; return; }
    }
    if (_state == Permission) _state = Finding;
    _looking = YES;
    _attempts++;
    _deadline = NSProcessInfo.processInfo.systemUptime + 10.;
    [self findWindow];
}

- (void)start {
    if (_closed) return;
    if (owner) { [self stop:Busy]; return; }
    owner = self;
    // Only the explicit connect action may ask. When viewing is already
    // allowed, continue discovery even if control is declined.
    if (![self canSend] && !promptedForControl && ![self hasPrompted:controlPrompt]) {
        __weak POPhoneWindow *weakSelf = self;
        dispatch_async(dispatch_get_main_queue(), ^{
            POPhoneWindow *session = weakSelf;
            if (!session || session != owner || session.closed || promptedForControl ||
                [session canSend] || [session hasPrompted:controlPrompt]) return;
            promptedForControl = YES;
            [session rememberPrompt:controlPrompt];
            [session requestControl];
        });
    }
    for (NSNotificationName name in @[NSWorkspaceWillSleepNotification,
                                       NSWorkspaceScreensDidSleepNotification,
                                       NSWorkspaceSessionDidResignActiveNotification]) {
        [NSWorkspace.sharedWorkspace.notificationCenter addObserver:self
                selector:@selector(pause:) name:name object:nil];
    }
    [self advance];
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
        [s advance];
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

uint64_t po_iphone_generation(void *session) {
    if (@available(macOS 15.0, *)) return [(__bridge POPhoneWindow *)session generation];
    return 0;
}

int po_iphone_navigate(void *session, uint64_t generation, int action) {
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *s = (__bridge POPhoneWindow *)session;
        if (s && NSThread.isMainThread && s == owner)
            return [s navigate:action generation:generation];
    }
    return InputStale;
}

void po_iphone_watch_swipes(void *session, uint64_t generation, uint32_t number) {
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *s = (__bridge POPhoneWindow *)session;
        if (!s || !NSThread.isMainThread || s != owner) return;
        NSView *view = number ? [NSApp windowWithWindowNumber:number].contentView : nil;
        if (!view || s.generation != generation || s.state != Capturing) {
            s.swipes = nil;
        } else if (s.swipes.view != view || s.swipes.generation != generation) {
            s.swipes = nil;
            s.swipes = [[POMirrorSwipes alloc] initWithView:view generation:generation];
        }
    }
}

int po_iphone_take_swipe(void *session, uint64_t generation, double *x, double *y) {
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *s = (__bridge POPhoneWindow *)session;
        if (!s || !NSThread.isMainThread || s != owner) return 0;
        POMirrorSwipes *swipes = s.swipes;
        int action = swipes.pending;
        swipes.pending = 0;
        if (action && generation == s.generation && generation == swipes.generation &&
            NSApp.active && swipes.view.window.keyWindow &&
            NSProcessInfo.processInfo.systemUptime - swipes.time < .25) {
            *x = swipes.cursor.x;
            *y = swipes.cursor.y;
            return action;
        }
    }
    return 0;
}

int po_iphone_input(void *session, uint64_t generation, int phase, double x, double y, double dx, double dy,
                    uint32_t milliseconds, int count) {
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *s = (__bridge POPhoneWindow *)session;
        if (s && NSThread.isMainThread && s == owner)
            return [s input:phase point:CGPointMake(x,y) delta:CGPointMake(dx,dy)
                  generation:generation duration:milliseconds count:count];
    }
    return InputStale;
}

bool po_iphone_input_available(void *session) {
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *s = (__bridge POPhoneWindow *)session;
        return NSThread.isMainThread && s && s == owner && !s.closed && [s inputAvailable];
    }
    return false;
}

// Explicit button only. Never change focus as a side effect of a gesture.
void po_iphone_show_mirror(void *session) {
    if (@available(macOS 15.0, *)) {
        POPhoneWindow *s = (__bridge POPhoneWindow *)session;
        if (NSThread.isMainThread && s && s == owner && !s.closed && systemMirror(s.app) &&
            s.state == Capturing && !CGRectIsEmpty([s currentBounds])) {
            [NSApp yieldActivationToApplication:s.app];
            [s.app activateWithOptions:0];
        }
    }
}

bool po_iphone_can_send(void) {
    return CGPreflightPostEventAccess();
}

void po_iphone_control_settings(void) {
    if (po_iphone_available() && !po_iphone_can_send()) {
        [NSWorkspace.sharedWorkspace openURL:[NSURL URLWithString:
            @"x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"]];
    }
}

// The wizard may request just the step the user chose. Do not create a
// capture or prompt for the next grant while the current step is visible.
void po_iphone_request_grant(bool control) {
    if (!po_iphone_available()) return;
    if (control ? po_iphone_can_send() : po_iphone_has_access()) return;
    NSString *key = control ? controlPrompt : screenPrompt;
    BOOL *asked = control ? &promptedForControl : &promptedForScreenAccess;
    if (!*asked && ![NSUserDefaults.standardUserDefaults boolForKey:key]) {
        *asked = YES;
        [NSUserDefaults.standardUserDefaults setBool:YES forKey:key];
        if (control) CGRequestPostEventAccess();
        else CGRequestScreenCaptureAccess();
    } else if (control) {
        po_iphone_control_settings();
    } else {
        po_iphone_open_settings();
    }
}

// A short-lived, single-use intent for an explicit "Restart and connect".
// No permission state is persisted. Consume even if the next launch can't resume.
static NSString *const resumeKey = @"PuppyOneMirrorResume";
void po_iphone_resume_after_restart(uint64_t scope) {
    [NSUserDefaults.standardUserDefaults setObject:@{@"scope": @(scope), @"time": NSDate.date}
                                             forKey:resumeKey];
}

uint64_t po_iphone_take_resume(void) {
    NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
    NSDictionary *entry = [defaults dictionaryForKey:resumeKey];
    if (!entry) return 0;
    [defaults removeObjectForKey:resumeKey];
    NSDate *when = entry[@"time"];
    if (![when isKindOfClass:NSDate.class] || ![entry[@"scope"] isKindOfClass:NSNumber.class]) return 0;
    NSTimeInterval age = -when.timeIntervalSinceNow;
    return (age >= 0 && age < 60.) ? [entry[@"scope"] unsignedLongLongValue] : 0;
}
