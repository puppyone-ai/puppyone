// macOS 15+ offline delegate test, no screen recording permission or device needed.
// xcrun clang -fobjc-arc -fblocks -mmacosx-version-min=15.0 -framework AppKit -framework ApplicationServices -framework CoreGraphics -framework ScreenCaptureKit -framework CoreMedia -framework CoreVideo tests/regression/workbench/unit/macos/iphone.m -o target/iphone-test && target/iphone-test
#import "../../../../../shared/rust/platform/src/platform/attached_devices/iphone_mirroring/native.m"
#include <assert.h>
#include <dlfcn.h>

@interface TestStream : NSObject
@property(nonatomic) NSUInteger stops;
@property(nonatomic) NSUInteger resizes;
@property(nonatomic) CGSize size;
@end
@implementation TestStream
- (void)stopCaptureWithCompletionHandler:(id)handler { self.stops++; }
- (void)updateConfiguration:(SCStreamConfiguration *)config
          completionHandler:(void (^)(NSError *))handler {
    self.resizes++;
    self.size = CGSizeMake(config.width, config.height);
    handler(nil);
}
@end

// Supply the same selectors as SCWindow/SCRunningApplication. No live content.
@interface TestWindow : NSObject
@property(nonatomic) CGRect frame;
@property(nonatomic) CGWindowID windowID;
@property(nonatomic) NSInteger windowLayer;
@property(nonatomic) BOOL isOnScreen;
@property(nonatomic) pid_t processID;
@property(nonatomic,copy) NSString *bundleIdentifier;
@end
@implementation TestWindow
- (id)owningApplication { return self; }
- (BOOL)onScreen { return self.isOnScreen; }
@end

static void checkWindow(void) {
    TestWindow *w = [TestWindow new];
    w.windowID = 12;
    w.processID = 42;
    w.bundleIdentifier = @"com.apple.ScreenContinuity";
    w.isOnScreen = YES;
    w.frame = CGRectMake(-320, 0, 300, 640);
    assert(eligibleWindow((id)w, 42));
    w.frame = CGRectMake(0, 20, 640, 300);
    assert(eligibleWindow((id)w, 42));
    assert(!eligibleWindow((id)w, 43));
    w.windowLayer = 1;
    assert(!eligibleWindow((id)w, 42));
    w.windowLayer = 0;
    w.bundleIdentifier = @"other";
    assert(!eligibleWindow((id)w, 42));
    w.bundleIdentifier = appID;
    w.isOnScreen = NO;
    assert(!eligibleWindow((id)w, 42));
    w.isOnScreen = YES;
    w.windowID = 0;
    assert(!eligibleWindow((id)w, 42));
    w.windowID = 12;
    w.frame = CGRectMake(0, 0, 30, 80);
    assert(!eligibleWindow((id)w, 42));
    w.frame = CGRectMake(0, 0, INFINITY, 720);
    assert(!eligibleWindow((id)w, 42));
}

static void sendFrame(POPhoneWindow *s, SCStream *source, SCFrameStatus status) {
    CVPixelBufferRef pixels = NULL;
    assert(CVPixelBufferCreate(NULL, 32, 64, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, NULL, &pixels) == 0);
    CMVideoFormatDescriptionRef format = NULL;
    assert(CMVideoFormatDescriptionCreateForImageBuffer(NULL, pixels, &format) == 0);
    CMSampleTimingInfo time = {kCMTimeInvalid, CMTimeMake(1, 30), kCMTimeInvalid};
    CMSampleBufferRef sample = NULL;
    assert(CMSampleBufferCreateReadyWithImageBuffer(NULL, pixels, format, &time, &sample) == 0);
    NSArray *a = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample, YES);
    NSMutableDictionary *first = a.firstObject;
    first[SCStreamFrameInfoStatus] = @(status);
    [s stream:source didOutputSampleBuffer:sample ofType:SCStreamOutputTypeScreen];
    CFRelease(sample);
    CFRelease(format);
    CVPixelBufferRelease(pixels);
}
static void checkOutput(void) {
    assert(CGSizeEqualToSize(captureSize(CGSizeMake(315, 657), 1), CGSizeMake(316, 658)));
    assert(CGSizeEqualToSize(captureSize(CGSizeMake(315, 657), 2), CGSizeMake(630, 1314)));
    assert(CGSizeEqualToSize(captureSize(CGSizeMake(2400, 1200), 3), CGSizeMake(4096, 2048)));
    assert(CGSizeEqualToSize(captureSize(CGSizeMake(NAN, 1200), 1), CGSizeZero));
    assert(CGSizeEqualToSize(captureSize(CGSizeMake(810, 390), NAN), CGSizeZero));
    assert(CGSizeEqualToSize(sourceSize(@{}), CGSizeZero));
    assert(CGSizeEqualToSize(sourceSize(@{ SCStreamFrameInfoScreenRect: @"bad" }), CGSizeZero));
    NSDictionary *landscape = @{
        SCStreamFrameInfoScreenRect: CFBridgingRelease(
            CGRectCreateDictionaryRepresentation(CGRectMake(-950, 20, 810, 390))),
        SCStreamFrameInfoScaleFactor: @2,
    };
    assert(CGSizeEqualToSize(sourceSize(landscape), CGSizeMake(1620, 780)));
    SCStreamConfiguration *config = configuration(sourceSize(landscape));
    assert(config.width == 1620 && config.height == 780);
    assert(!config.capturesAudio && !config.captureMicrophone && !config.includeChildWindows);
    assert(config.preservesAspectRatio && !config.showsCursor);
    assert(config.queueDepth == 3 && CMTimeCompare(config.minimumFrameInterval, CMTimeMake(1,60)) == 0);
    assert(config.captureResolution == SCCaptureResolutionBest && config.ignoreGlobalClipSingleWindow);
    assert(CGSizeEqualToSize(captureSize(CGSizeMake(390, 844), 3), CGSizeMake(1170, 2532)));
    assert(config.pixelFormat == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
}

static void checkResizeAndInactivity(void) {
    POPhoneWindow *s = [POPhoneWindow new];
    TestStream *stream = [TestStream new];
    SCStream *source = (id)stream;
    s.stream = source;
    s.outputSize = CGSizeMake(360, 780);
    [s followSize:s.outputSize];
    assert(!s.resizeScheduled);
    [s followSize:CGSizeMake(720, 1560)];
    [s followSize:CGSizeMake(1560, 720)];
    assert(s.resizeScheduled);
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2.];
    while (s.resizeScheduled && deadline.timeIntervalSinceNow > 0) {
        [NSRunLoop.currentRunLoop runMode:NSDefaultRunLoopMode
                             beforeDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
    }
    assert(!s.resizeScheduled && stream.resizes == 1);
    assert(CGSizeEqualToSize(s.outputSize, CGSizeMake(1560, 720)));
    sendFrame(s, source, SCFrameStatusComplete);
    [s endStream:(id)[TestStream new]];
    assert(s.pending && !s.closed);
    if (@available(macOS 15.2, *)) {
        [s streamDidBecomeInactive:source];
    } else {
        [s stream:source didStopWithError:[NSError errorWithDomain:@"test" code:1 userInfo:nil]];
    }
    assert(s.closed && !s.pending && s.state == Interrupted && stream.stops == 1);
    [s followSize:CGSizeMake(390, 840)];
    assert(!s.resizeScheduled);
}

// Only replace system effects. The real permission, launch, polling, window
// validation, cancellation and first-frame logic run in the production class.
@interface TestApplication : NSObject
@property(nonatomic,copy) NSString *bundleIdentifier;
@property(nonatomic,copy) NSURL *bundleURL;
@property(nonatomic) pid_t processIdentifier;
@property(nonatomic,getter=isTerminated) BOOL terminated;
@property(nonatomic,getter=isHidden) BOOL hidden;
@end
@implementation TestApplication
- (BOOL)unhide { self.hidden = NO; return YES; }
@end

@interface TestConnection : POPhoneWindow
@property(nonatomic) BOOL authorized;
@property(nonatomic) BOOL controlDenied;
@property(nonatomic) NSUInteger controlRequests;
@property(nonatomic) NSUInteger requests;
@property(nonatomic, copy) NSString *lastPrompt;
@property(nonatomic) NSUInteger launches;
@property(nonatomic) NSUInteger queries;
@property(nonatomic) NSUInteger captures;
@property(nonatomic,copy) NSArray *running;
@property(nonatomic) CGWindowID selected;
@end
@implementation TestConnection
- (BOOL)hasPrompted:(NSString *)key { return [self.lastPrompt isEqualToString:key]; }
- (void)rememberPrompt:(NSString *)key { self.lastPrompt = key; }
- (BOOL)hasAccess { return self.authorized; }
- (BOOL)canSend { return !self.controlDenied; }
- (void)requestControl { self.controlRequests++; }
- (void)requestAccess { self.requests++; }
- (NSArray *)runningMirrors { return self.running; }
- (void)launch { self.launches++; }
- (void)findWindow { self.queries++; }
- (void)streamWindow:(SCWindow *)window {
    self.captures++;
    self.selected = window.windowID;
    self.replacementDeadline = 0;
    self.stream = (id)[TestStream new];
    self.state = Finding;
}
@end

static void drainMainQueue(void) {
    __block BOOL done = NO;
    dispatch_async(dispatch_get_main_queue(), ^{ done = YES; });
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2.];
    while (!done && deadline.timeIntervalSinceNow > 0) {
        [NSRunLoop.currentRunLoop runMode:NSDefaultRunLoopMode
                             beforeDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
    }
    assert(done);
}

static TestWindow *mirrorWindow(CGWindowID windowID, pid_t processID) {
    TestWindow *w = [TestWindow new];
    w.windowID = windowID;
    w.processID = processID;
    w.bundleIdentifier = appID;
    w.isOnScreen = YES;
    w.frame = CGRectMake(-320, 0, 335, 690);
    return w;
}

static void checkAutomaticConnection(void) {
    TestApplication *mirror = [TestApplication new];
    mirror.bundleURL = [NSURL fileURLWithPath:appPath];
    mirror.processIdentifier = 42;
    mirror.bundleIdentifier = appID;
    TestApplication *other = [TestApplication new];
    other.bundleURL = [NSURL fileURLWithPath:@"/Applications/Other.app"];
    other.processIdentifier = 43;
    other.bundleIdentifier = appID;
    TestWindow *first = mirrorWindow(12, 42);
    TestWindow *second = mirrorWindow(13, 42);
    TestWindow *foreign = mirrorWindow(14, 43);
    assert(systemMirror((id)mirror) && !systemMirror((id)other));

    // Existing mirror connects without requests, launch, picker or confirmation.
    TestConnection *s = [TestConnection new];
    s.authorized = YES;
    s.running = @[other, mirror];
    [s start];
    [s advance];
    assert(s.queries == 1 && !s.launches && !s.requests);
    [s didFind:(id)@[foreign, first] error:nil];
    assert(s.captures == 1 && s.selected == 12);
    sendFrame(s, s.stream, SCFrameStatusComplete);
    int state = 0;
    CVPixelBufferRef image = po_iphone_poll((__bridge void *)s, &state);
    assert(image && state == Capturing && s.queries == 1);
    CVPixelBufferRelease(image);
    [s stop:Interrupted];

    // Cancelling before the dispatched request must not consume the prompt.
    s = [TestConnection new];
    [s start]; [s stop:Interrupted]; drainMainQueue();
    assert(!s.requests && !promptedForScreenAccess);

    // If both are missing, only control may prompt until it is granted.
    s = [TestConnection new]; s.controlDenied = YES;
    [s start]; [s stop:Interrupted]; drainMainQueue();
    assert(!s.controlRequests && !promptedForControl);
    s = [TestConnection new]; s.controlDenied = YES;
    [s start]; [s advance]; drainMainQueue(); [s advance]; drainMainQueue();
    assert(s.state == Permission && s.controlRequests == 1 && !s.requests && !s.launches);
    s.controlDenied = NO;
    [s advance]; [s advance]; drainMainQueue();
    assert(s.controlRequests == 1 && s.requests == 1);
    [s stop:Interrupted];
    promptedForScreenAccess = NO;
    // Screen-only users get a picture immediately, even before the first tap.
    promptedForControl = NO;
    s = [TestConnection new]; s.controlDenied = YES; s.authorized = YES;
    [s start]; drainMainQueue();
    assert(s.launches == 1 && s.controlRequests == 1 && !s.requests);
    [s stop:Interrupted];
    promptedForControl = NO;
    s = [TestConnection new]; s.controlDenied = YES; s.lastPrompt = controlPrompt;
    [s start]; [s advance]; drainMainQueue();
    assert(!s.controlRequests && !s.requests && !s.launches);
    [s stop:Interrupted];

    // First use asks once. Granting access progresses the same request.
    s = [TestConnection new];
    [s start];
    [s advance]; [s advance];
    drainMainQueue();
    assert(s.state == Permission && s.requests == 1 && !s.queries && !s.launches);
    s.authorized = YES;
    [s advance]; [s advance];
    assert(s.state == Opening && s.launches == 1 && s.queries == 0);
    [s didOpen:(id)mirror];
    assert(s.queries == 1);
    [s didFind:(id)@[first,second] error:nil];
    assert(s.state == Ambiguous && !s.captures);
    [s advance];
    [s didFind:(id)@[first] error:nil];
    assert(s.selected == 12 && s.captures == 1 && s.launches == 1);
    [s stop:Interrupted];

    // A new drawer in the same process only observes the current grant.
    // It may continue when access is allowed, but must not prompt again.
    s = [TestConnection new];
    [s start]; [s advance]; drainMainQueue();
    assert(s.state == Permission && !s.requests && !s.launches && !s.queries);
    s.authorized = YES;
    [s advance];
    assert(s.state == Opening && s.launches == 1 && !s.requests);
    [s stop:Interrupted];

    // A restarted process reads the marker, but never infers an OS grant.
    promptedForScreenAccess = NO;
    s = [TestConnection new];
    s.lastPrompt = screenPrompt;
    [s start]; [s advance]; drainMainQueue();
    assert(s.state == Permission && !s.requests && !s.launches && !s.queries);
    s.authorized = YES;
    [s advance];
    assert(s.state == Opening && !s.requests);
    [s stop:Interrupted];
    promptedForScreenAccess = YES;

    // No window yet, then one reopen even after long verification. Other
    // windows never become a source and no manual click is needed to resume.
    s = [TestConnection new];
    s.running = @[mirror];
    s.authorized = YES;
    [s start];
    [s didFind:(id)@[foreign] error:nil];
    [s advance];
    [s didFind:@[] error:nil];
    assert(s.state == Opening && s.launches == 1 && !s.captures);
    [s didOpen:(id)mirror];
    for (int i = 0; i < 12; ++i) {
        [s didFind:(id)@[foreign] error:nil];
        [s advance];
    }
    assert(s.state == Waiting && s.launches == 1 && !s.captures);
    [s didFind:(id)@[first] error:nil];
    assert(s.selected == 12 && !s.requests);

    // Replacing Apple's setup window clears pixels and follows only that
    // same process. A late frame/stop from the previous stream is harmless.
    SCStream *old = s.stream;
    sendFrame(s, old, SCFrameStatusComplete);
    [s windowDisappeared:old];
    assert(s.state == Finding && !s.pending && !s.stream);
    [s advance]; [s didFind:(id)@[foreign, second] error:nil];
    assert(s.captures == 2 && s.selected == 13 && s.launches == 1);
    [s endStream:old];
    sendFrame(s, old, SCFrameStatusComplete);
    assert(!s.pending && !s.closed);
    sendFrame(s, s.stream, SCFrameStatusComplete);
    assert(s.pending && s.state == Capturing);
    [s windowDisappeared:s.stream];
    s.replacementDeadline = 1;
    [s advance];
    assert(s.closed && s.state == Interrupted && !s.pending && !owner);

    // An explicit user stop must never be silently restarted.
    s = [TestConnection new]; s.authorized = YES; s.running = @[mirror];
    [s start]; [s didFind:(id)@[first] error:nil];
    [s stream:s.stream didStopWithError:[NSError errorWithDomain:SCStreamErrorDomain
                                      code:SCStreamErrorUserStopped userInfo:nil]];
    [s advance];
    assert(s.closed && !s.stream && s.queries == 1 && !s.launches);

    s = [TestConnection new]; s.authorized = YES; s.running = @[mirror];
    [s start]; [s didFind:(id)@[first] error:nil];
    s.authorized = NO;
    [s windowDisappeared:s.stream];
    [s advance];
    assert(s.closed && s.state == Interrupted && !s.requests && !s.pending);

    // Dismissal wins over each asynchronous boundary.
    s = [TestConnection new];
    [s start]; [s stop:Interrupted];
    drainMainQueue();
    assert(!s.requests && !s.launches && !s.queries);
    s = [TestConnection new]; s.authorized = YES;
    [s start]; [s stop:Interrupted];
    [s didOpen:(id)mirror];
    assert(!s.queries && s.state == Interrupted);
    s = [TestConnection new]; s.authorized = YES; s.running = @[mirror];
    [s start]; [s stop:Interrupted];
    [s didFind:(id)@[first] error:nil];
    assert(!s.captures && !s.pending && !owner);

    s = [TestConnection new]; s.authorized = YES;
    [s start]; [s didOpen:(id)other];
    assert(s.closed && s.state == Unavailable && !s.queries);
    s = [TestConnection new]; s.authorized = YES;
    [s start]; s.deadline = 0; [s advance]; [s didOpen:(id)mirror];
    assert(s.closed && !s.queries && !owner);
    puts("PASS: reuse, single grant, automatic launch and reopen, ambiguous windows, delayed setup, window replacement, explicit stop, cancellation, timeout");
}

@interface InputConnection : TestConnection
@property(nonatomic) BOOL allowed;
@property(nonatomic) BOOL unsupported;
@property(nonatomic) CGEventType failType;
@property(nonatomic) POMirrorButton lastButton;
@property(nonatomic) NSTimeInterval downTime;
@property(nonatomic) NSTimeInterval held;
@property(nonatomic) NSUInteger sent;
@property(nonatomic) CGRect bounds;
@property(nonatomic) CGEventType lastType;
@property(nonatomic) CGPoint lastPoint;
@property(nonatomic) int phase;
@property(nonatomic) int hovers;
@property(nonatomic) int contacts;
@property(nonatomic) int dx;
@property(nonatomic) int dy;
@end

@implementation InputConnection
- (BOOL)canSend { return self.allowed; }
- (CGRect)currentBounds { return self.bounds; }
- (BOOL)inputAvailable { return !self.unsupported && !self.inputFailed; }
// Both transports are intercepted. Never send an event to a live application.
- (BOOL)postButton:(POMirrorButton)button {
    assert(button.window == self.windowID && button.routing == 0x10);
    assert(button.length == 248 && button.sequence > 0);
    assert(button.clicks == 1 || button.clicks == 2);
    assert(fabs(button.local.x - (button.desktop.x - self.bounds.origin.x)) < .001);
    assert(fabs(button.local.y - (button.desktop.y - self.bounds.origin.y)) < .001);
    if (button.type == kCGEventLeftMouseDown) {
        assert(button.pressure == UINT8_MAX);
        self.downTime = NSProcessInfo.processInfo.systemUptime;
    } else {
        assert(button.type == kCGEventLeftMouseUp && button.pressure == 0);
        assert(self.lastType == kCGEventLeftMouseDown && self.lastButton.sequence == button.sequence);
        assert(self.lastButton.clicks == button.clicks && CGPointEqualToPoint(self.lastPoint, button.desktop));
        self.held = NSProcessInfo.processInfo.systemUptime - self.downTime;
    }
    self.lastButton = button;
    self.lastType = button.type;
    self.lastPoint = button.desktop;
    self.sent++;
    return button.type != self.failType;
}
- (void)sendEvent:(CGEventRef)event {
    assert(CGEventGetType(event) == kCGEventScrollWheel || CGEventGetType(event) == kCGEventMouseMoved);
    assert((CGWindowID)[NSEvent eventWithCGEvent:event].windowNumber == self.windowID);
    CGPoint (*read)(CGEventRef) = dlsym(RTLD_DEFAULT, "CGEventGetWindowLocation");
    assert(read);
    CGPoint local = read(event), screen = CGEventGetLocation(event);
    assert(fabs(local.x - (screen.x - self.bounds.origin.x)) < .001);
    assert(fabs(local.y - (screen.y - self.bounds.origin.y)) < .001);
    assert(CGEventGetIntegerValueField(event, kCGEventTargetUnixProcessID) == self.app.processIdentifier);
    assert(CGEventGetIntegerValueField(event, (CGEventField)52) == self.windowID);
    if (CGEventGetType(event) == kCGEventMouseMoved) { self.hovers++; return; }
    if (CGEventGetIntegerValueField(event, kCGScrollWheelEventScrollPhase) == kCGScrollPhaseMayBegin) {
        assert(self.hovers == self.contacts+1);
        assert(!CGEventGetIntegerValueField(event, kCGScrollWheelEventPointDeltaAxis1));
        assert(!CGEventGetIntegerValueField(event, kCGScrollWheelEventPointDeltaAxis2));
        self.contacts++;
        return;
    }
    self.lastType = CGEventGetType(event);
    self.lastPoint = screen;
    self.sent++;
    self.phase = (int)CGEventGetIntegerValueField(event, kCGScrollWheelEventScrollPhase);
    self.dx = (int)CGEventGetIntegerValueField(event, kCGScrollWheelEventPointDeltaAxis2);
    self.dy = (int)CGEventGetIntegerValueField(event, kCGScrollWheelEventPointDeltaAxis1);
}
@end

static void awaitRelease(InputConnection *s) {
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2.];
    while (s.pendingRelease && deadline.timeIntervalSinceNow > 0)
        [NSRunLoop.currentRunLoop runMode:NSDefaultRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
    assert(!s.pendingRelease);
}

static InputConnection *fixtureInput(void) {
    InputConnection *s = [InputConnection new];
    owner = s;
    s.windowID = 7854;
    s.generation = 7;
    s.authorized = YES;
    s.state = Capturing;
    s.stream = (id)[TestStream new];
    TestApplication *app = [TestApplication new];
    app.bundleIdentifier = appID;
    app.bundleURL = [NSURL fileURLWithPath:appPath];
    app.processIdentifier = 42;
    s.app = (id)app;
    s.bounds = CGRectMake(-500, 100, 340, 740);
    s.windowSize = s.bounds.size;
    return s;
}

static void checkInput(void) {
    InputConnection *s = fixtureInput();
    TestApplication *app = (id)s.app;
    void *h = (__bridge void *)s;
    assert(po_iphone_input(h,7,-1,.5,.2,0,.02,0,1) == InputPermission && !s.controlRequests);
    for(int i=0; i<3; i++) assert(po_iphone_input(h,7,0,.5,.2,0,0,0,1) == InputPermission);
    assert(!s.controlRequests && !s.sent && !s.requests);
    promptedForControl = NO;
    assert(po_iphone_input(h,7,0,.5,.2,0,0,0,1) == InputPermission && !s.controlRequests);
    s.allowed = YES;
    assert(po_iphone_input(h,7,0,.5,.2,0,0,0,1) == InputSent);
    assert(s.sent==1 && s.lastType==kCGEventLeftMouseDown);
    awaitRelease(s);
    assert(s.held >= .045);
    assert(s.sent==2 && s.lastType==kCGEventLeftMouseUp && CGPointEqualToPoint(s.lastPoint, CGPointMake(-330,248)));
    assert(po_iphone_input(h,7,1,.5,.2,-.1,.05,0,1) == InputSent);
    assert(s.sent==3 && s.lastType==kCGEventScrollWheel && s.phase==1 && s.dx==-34 && s.dy==37);
    assert(s.hovers==1 && s.contacts==1);
    assert(po_iphone_input(h,7,4,.5,.2,0,0,0,1)==InputSent && s.phase==4);
    assert(s.sent==4);
    // A moved window needs a fresh desktop location, never a second scale
    // or a bottom-left flip of the point within the captured picture.
    s.bounds=CGRectMake(1670, -810, 340, 740);
    s.sent=0;
    assert(po_iphone_input(h,7,0,.25,.75,0,0,0,1) == InputSent);
    awaitRelease(s);
    assert(s.sent==2 && CGPointEqualToPoint(s.lastPoint, CGPointMake(1755,-255)));
    assert(po_iphone_input(h,6,0,.5,.2,0,0,0,1) == InputStale);
    assert(po_iphone_input(h,7,0,NAN,.2,0,0,0,1) == InputStale);
    assert(po_iphone_input(h,7,0,1,.2,0,0,0,1) == InputStale);
    s.windowSize=CGSizeMake(740,340);
    assert(po_iphone_input(h,7,0,.5,.2,0,0,0,1) == InputStale);
    s.windowSize=s.bounds.size;
    app.hidden=YES;
    assert(po_iphone_input(h,7,0,.5,.2,0,0,0,1) == InputStale);
    app.hidden=NO;
    app.bundleIdentifier=@"unrelated";
    assert(po_iphone_input(h,7,0,.5,.2,0,0,0,1) == InputStale);
    app.bundleIdentifier=appID;
    [s stop:Interrupted];
    assert(po_iphone_input(h,7,0,.5,.2,0,0,0,1) == InputStale && s.sent==2 && !s.launches);
    puts("PASS: window-scoped click, scroll, coordinates, permissions, replacement, rotation, invalid targets and stop");
}

static void checkFineScroll(void) {
    InputConnection *s = fixtureInput();
    s.allowed = YES;
    void *h = (__bridge void *)s;
    // Ten sub-pixel samples must travel the same distance as one combined move.
    for (int wheel = 0; wheel <= 1; wheel++) {
        int x = 0, y = 0;
        for (int i = 0; i < 10; i++) {
            int phase = wheel ? -1 : (i ? kCGScrollPhaseChanged : kCGScrollPhaseBegan);
            assert(po_iphone_input(h,7,phase,.5,.2,.4/340.,-.3/740.,0,0) == InputSent);
            x += s.dx;
            y += s.dy;
        }
        assert(x == 4 && y == -3);
        if (wheel) [s endWheel];
        else assert(po_iphone_input(h,7,kCGScrollPhaseEnded,.5,.2,0,0,0,0) == InputSent);
        assert(!s.dx && !s.dy);
    }
    for (int i = 0; i < 2; i++) {
        assert(po_iphone_input(h,7,kCGScrollPhaseBegan,.5,.2,.4/340.,-.3/740.,0,0) == InputSent);
        assert(!s.dx && !s.dy);
        assert(po_iphone_input(h,7,kCGScrollPhaseCancelled,.5,.2,0,0,0,0) == InputSent);
        assert(!s.dx && !s.dy);
    }
    [s stop:Interrupted];
    puts("PASS: fractional scroll distance and gesture isolation");
}

static void checkTimedDelivery(void) {
    InputConnection *s = fixtureInput();
    s.allowed = YES;
    void *h = (__bridge void *)s;
    s.unsupported = YES;
    assert(!po_iphone_input_available(h));
    assert(po_iphone_input(h,7,0,.5,.5,0,0,0,1) == InputPreview && !s.sent);
    s.unsupported = NO;
    assert(po_iphone_input(h,7,0,.5,.5,0,0,50,3) == InputStale && !s.sent);
    assert(po_iphone_input(h,7,0,.5,.5,0,0,50,1) == InputSent && s.sent == 1);
    assert(po_iphone_input(h,7,0,.5,.5,0,0,120,2) == InputSent && s.sent == 3);
    assert(s.lastButton.clicks == 2);
    awaitRelease(s);
    assert(s.sent == 4 && s.held >= .11);
    s.failType = kCGEventLeftMouseUp;
    assert(po_iphone_input(h,7,0,.5,.5,0,0,0,1) == InputSent);
    awaitRelease(s);
    assert(!po_iphone_input_available(h));
    s = fixtureInput();
    s.allowed = YES;
    s.failType = kCGEventLeftMouseDown;
    assert(po_iphone_input((__bridge void *)s,7,0,.5,.5,0,0,0,1) == InputPreview);
    assert(s.sent == 1 && !s.pendingRelease && s.inputFailed);

    // Run the delayed completion against each change deterministically.
    for (int n=0; n<11; n++) {
        s = fixtureInput();
        s.allowed = YES;
        TestApplication *app = (id)s.app;
        assert(po_iphone_input((__bridge void *)s,7,0,.3,.7,0,0,60,1) == InputSent);
        assert(s.sent == 1);
        void (^late)(void) = s.pendingRelease;
        switch(n) {
            case 0: s.windowID++; break;
            case 1: s.generation++; break;
            case 2: app.hidden = YES; break;
            case 3: s.allowed = NO; break;
            case 4: [s stop:Interrupted]; break;
            case 5: s.stream = (id)[TestStream new]; break;
            case 6: s.resizeScheduled = YES; break;
            case 7: owner = nil; break;
            case 8: s.bounds = CGRectOffset(s.bounds,20,10); break;
            case 9: s.authorized = NO; break;
            case 10: app.processIdentifier++; break;
        }
        late();
        assert(s.sent == 1);
        [s stop:Interrupted];
    }
    puts("PASS: timed pairs, double clicks, unsupported API, failed posts and 11 stale release cases");
}

static void checkNavigation(void) {
    InputConnection *s = fixtureInput();
    void *h = (__bridge void *)s;
    assert(po_iphone_navigate(h,7,MirrorHome)==InputPermission && !s.controlRequests);
    s.allowed = YES;
    assert(po_iphone_navigate(h,6,MirrorSwitcher)==InputStale);
    assert(po_iphone_navigate(h,7,4)==InputStale);
    assert(po_iphone_navigate(h,7,0)==InputStale);
    s.unsupported = YES;
    assert(po_iphone_navigate(h,7,MirrorSearch)==InputPreview);
    assert(mirrorSwipeDirection(CGPointMake(.01,.25))==MirrorSwitcher);
    assert(mirrorSwipeDirection(CGPointMake(.01,-.25))==MirrorHome);
    assert(!mirrorSwipeDirection(CGPointMake(.02,.08)));
    assert(!mirrorSwipeDirection(CGPointMake(.24,.21)));
    POMirrorSwipes *tracker = [POMirrorSwipes new];
    CGPoint start = CGPointMake(.5,.3), end = CGPointMake(.5,.6), p = CGPointMake(120,290);
    for (int fingers = 2; fingers <= 4; fingers += 2) {
        [tracker track:fingers center:start cursor:p];
        [tracker track:fingers center:end cursor:p];
        assert(!tracker.pending);
    }
    [tracker track:3 center:start cursor:p];
    [tracker track:3 center:end cursor:CGPointZero];
    assert(tracker.pending == MirrorSwitcher && CGPointEqualToPoint(tracker.cursor,p));
    tracker.pending = 0;
    [tracker track:3 center:end cursor:p];
    [tracker track:0 center:CGPointZero cursor:p];
    [tracker record:MirrorSwitcher];
    assert(!tracker.pending);
    tracker.time -= 1.;
    [tracker track:3 center:end cursor:p];
    [tracker track:3 center:start cursor:p];
    assert(tracker.pending == MirrorHome);
    s.unsupported = NO;
    assert(po_iphone_input(h,7,-1,.5,.2,0,-.05,0,0)==InputSent && s.phase==1 && s.dy==-37);
    assert(po_iphone_input(h,7,-1,.5,.2,0,.05,0,0)==InputSent && s.phase==2 && s.dy==37);
    NSDate *until = [NSDate dateWithTimeIntervalSinceNow:1.];
    while (s.pendingScrollEnd && until.timeIntervalSinceNow>0)
        [NSRunLoop.currentRunLoop runMode:NSDefaultRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
    assert(s.sent==3 && s.phase==4 && !s.dx && !s.dy && !s.pendingScrollEnd);
    assert(s.hovers==1 && s.contacts==1);
    assert(po_iphone_input(h,7,-1,.5,.2,-.1,0,0,0)==InputSent && s.phase==1);
    s.generation++;
    [s endWheel];
    assert(s.sent==4);
    [s stop:Interrupted];
    assert(po_iphone_navigate(h,8,MirrorHome)==InputStale);
    puts("PASS: scoped navigation, swipe thresholds, wheel direction, timed lift and stale lift");
}

int main(void) {
    @autoreleasepool {

        checkWindow();
        checkAutomaticConnection();
        checkOutput();
        checkInput();
        checkFineScroll();
        checkTimedDelivery();
        checkNavigation();
        checkResizeAndInactivity();
        for (NSNumber *cause in @[@(SCFrameStatusBlank), @(SCFrameStatusSuspended), @(SCFrameStatusStopped)]) {
            POPhoneWindow *s = [POPhoneWindow new];
            TestStream *stream = [TestStream new];
            SCStream *source = (id)stream;
            s.stream = source;
            owner = s;
            POPhoneWindow *second = [POPhoneWindow new];
            [second start];
            assert(second.state == Busy && owner == s);
            void *h = (__bridge_retained void *)s;
            int state;
            sendFrame(s, (id)[TestStream new], SCFrameStatusComplete);
            assert(!po_iphone_poll(h, &state) && state == Finding);
            sendFrame(s, source, SCFrameStatusComplete);
            CVPixelBufferRef image = po_iphone_poll(h, &state);
            assert(state == Capturing && image && CVPixelBufferGetHeight(image) == 64);
            CVPixelBufferRelease(image);
            assert(!po_iphone_poll(h, &state) && state == Capturing);
            sendFrame(s, source, SCFrameStatusIdle);
            assert(!po_iphone_poll(h, &state) && state == Capturing);
            sendFrame(s, source, SCFrameStatusComplete);
            sendFrame(s, source, cause.integerValue);
            assert(!po_iphone_poll(h, &state) && state == Interrupted && !owner);
            sendFrame(s, source, SCFrameStatusComplete);
            assert(!po_iphone_poll(h, &state) && state == Interrupted);
            po_iphone_stop(h);
            assert(s.closed && stream.stops == 1);
        }
        puts("PASS: source, video only, resize, inactivity, exclusive owner, frame handoff, idle, blank, suspension, stop, late callbacks");
    }
}
