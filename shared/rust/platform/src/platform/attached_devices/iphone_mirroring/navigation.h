// Only the three standard iPhone Mirroring navigation commands. Never send
// keys to the front app or infer commands from translated menu titles.
#pragma once
#import <ApplicationServices/ApplicationServices.h>

enum { MirrorHome = 1, MirrorSwitcher = 2, MirrorSearch = 3 };

static id mirrorAttribute(AXUIElementRef element, CFStringRef name) {
    CFTypeRef value = NULL;
    if (!element || AXUIElementCopyAttributeValue(element, name, &value) != kAXErrorSuccess) return nil;
    return CFBridgingRelease(value);
}

static BOOL mirrorFocusedAt(AXUIElementRef application, CGRect expected) {
    id window = mirrorAttribute(application, kAXFocusedWindowAttribute);
    if (!window) return NO;
    id origin = mirrorAttribute((__bridge AXUIElementRef)window, kAXPositionAttribute);
    id size = mirrorAttribute((__bridge AXUIElementRef)window, kAXSizeAttribute);
    CGRect actual = CGRectZero;
    return origin && size &&
        AXValueGetValue((__bridge AXValueRef)origin, kAXValueCGPointType, &actual.origin) &&
        AXValueGetValue((__bridge AXValueRef)size, kAXValueCGSizeType, &actual.size) &&
        CGRectEqualToRect(actual, expected);
}

// Require an unambiguous, enabled Command-number item in Apple's menu bar.
// Read only one submenu level. No history, app content, or phone data.
static id mirrorNavigationItem(AXUIElementRef app, int action) {
    if (action < MirrorHome || action > MirrorSearch) return nil;
    NSString *digit = @(action).stringValue;
    id bar = mirrorAttribute(app, kAXMenuBarAttribute);
    id match = nil;
    for (id group in mirrorAttribute((__bridge AXUIElementRef)bar, kAXChildrenAttribute)) {
        for (id menu in mirrorAttribute((__bridge AXUIElementRef)group, kAXChildrenAttribute)) {
            for (id item in mirrorAttribute((__bridge AXUIElementRef)menu, kAXChildrenAttribute)) {
                AXUIElementRef entry = (__bridge AXUIElementRef)item;
                if (![digit isEqual:mirrorAttribute(entry, kAXMenuItemCmdCharAttribute)] ||
                    ![@0 isEqual:mirrorAttribute(entry, kAXMenuItemCmdModifiersAttribute)]) continue;
                if (match || ![mirrorAttribute(entry, kAXEnabledAttribute) boolValue]) return nil;
                match = item;
            }
        }
    }
    return match;
}

// AppKit reserves some swipes for macOS. Observe only events it gives this
// window, without consuming or changing the user's system gesture settings.
static int mirrorSwipeDirection(CGPoint travel) {
    if (fabs(travel.y) < .13 || fabs(travel.y) < 1.5 * fabs(travel.x)) return 0;
    return travel.y > 0 ? MirrorSwitcher : MirrorHome;
}

@interface POMirrorSwipes : NSObject
@property(nonatomic, weak) NSView *view;
@property(nonatomic, strong) id monitor;
@property(nonatomic) BOOL addedIndirect;
@property(nonatomic) BOOL tracking;
@property(nonatomic) BOOL recognized;
@property(nonatomic) CGPoint start;
@property(nonatomic) CGPoint cursor;
@property(nonatomic) int pending;
@property(nonatomic) NSTimeInterval time;
@property(nonatomic) uint64_t generation;
@end

@implementation POMirrorSwipes
- (void)dealloc {
    if (_monitor) [NSEvent removeMonitor:_monitor];
    if (_addedIndirect) self.view.allowedTouchTypes &= ~NSTouchTypeMaskIndirect;
}
- (void)record:(int)action {
    NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
    // The same gesture can produce a stream of touches and a discrete swipe.
    if (action && !_recognized && now - _time > .35) {
        _recognized = YES;
        _pending = action;
        _time = now;
    }
}
- (void)track:(NSUInteger)count center:(CGPoint)center cursor:(CGPoint)p {
    if (count != 3) {
        _tracking = NO;
        if (count == 0) _recognized = NO;
        return;
    }
    if (!_tracking) {
        _tracking = YES;
        _start = center;
        _cursor = p;
        return;
    }
    [self record:mirrorSwipeDirection(CGPointMake(center.x-_start.x, center.y-_start.y))];
}
- (void)observe:(NSEvent *)event {
    NSView *view = _view;
    NSWindow *window = view.window;
    if (!window || event.window != window || !window.keyWindow || !NSApp.active ||
        window.attachedSheet || window.miniaturized) {
        _tracking = NO;
        return;
    }
    CGPoint p = [view convertPoint:event.locationInWindow fromView:nil];
    if (!view.flipped) p.y = view.bounds.size.height - p.y;
    if (event.type == NSEventTypeSwipe) {
        if (!_recognized && (event.phase == NSEventPhaseNone || event.phase == NSEventPhaseEnded)) {
            if (!_pending) _cursor = p;
            [self record:mirrorSwipeDirection(CGPointMake(event.deltaX, event.deltaY))];
        }
        _recognized = NO;
        _tracking = NO;
        return;
    }
    NSSet<NSTouch *> *touches = [event touchesMatchingPhase:NSTouchPhaseTouching inView:nil];
    if (touches.count != 3) {
        [self track:touches.count center:CGPointZero cursor:p];
        return;
    }
    CGPoint center = CGPointZero;
    for (NSTouch *touch in touches) {
        if (touch.type != NSTouchTypeIndirect || touch.resting) { _tracking = NO; return; }
        center.x += touch.normalizedPosition.x / 3.;
        center.y += touch.normalizedPosition.y / 3.;
    }
    [self track:touches.count center:center cursor:p];
}
- (instancetype)initWithView:(NSView *)view generation:(uint64_t)generation {
    if ((self = [super init])) {
        _view = view;
        _generation = generation;
        _addedIndirect = !(view.allowedTouchTypes & NSTouchTypeMaskIndirect);
        if (_addedIndirect) view.allowedTouchTypes |= NSTouchTypeMaskIndirect;
        __weak POMirrorSwipes *weakSelf = self;
        _monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskGesture | NSEventMaskSwipe
            handler:^NSEvent *(NSEvent *event) {
                [weakSelf observe:event];
                return event;
            }];
    }
    return self;
}
@end
