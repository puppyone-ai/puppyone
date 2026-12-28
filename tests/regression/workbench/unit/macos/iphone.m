// macOS 15+ offline delegate test, no screen recording permission or device needed.
// xcrun clang -fobjc-arc -fblocks -mmacosx-version-min=15.0 -framework AppKit -framework CoreGraphics -framework ScreenCaptureKit -framework CoreMedia -framework CoreVideo tests/regression/workbench/unit/macos/iphone.m -o target/iphone-test && target/iphone-test
#import "../../../../../shared/rust/platform/src/platform/iphone_mirroring.m"
#include <assert.h>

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
    assert(CGSizeEqualToSize(captureSize(CGSizeMake(2400, 1200), 3), CGSizeMake(2048, 1024)));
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
    assert(config.queueDepth == 4 && CMTimeCompare(config.minimumFrameInterval, CMTimeMake(1,30)) == 0);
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

int main(void) {
    @autoreleasepool {

        checkWindow();
        checkOutput();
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
