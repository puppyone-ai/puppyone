// Window-scoped transport for iPhone Mirroring. Included by iphone_mirroring.m only.
// The private SkyLight ABI is isolated here. The layout and window targeting were
// cross-checked against Async-IO.org's mirroir-mcp, SkyLightWindowInput.swift
// (Apache-2.0, revision 77048a873fb0). No key-window or activation records.
#pragma once
#import <AppKit/AppKit.h>
#import <dlfcn.h>
#include <stddef.h>
#include <stdint.h>

typedef struct {
    uint32_t reserved;
    uint32_t length;
    uint32_t type;
    uint32_t padding;
    CGPoint desktop;
    CGPoint local;
    uint8_t unused[10];
    uint16_t routing;
    CGWindowID window;
    uint8_t data[74];
    int16_t sequence;
    int32_t clicks;
    uint8_t pressure;
    uint8_t tail[103];
} POMirrorButton;
_Static_assert(sizeof(POMirrorButton) == 248 && offsetof(POMirrorButton, desktop) == 16 &&
               offsetof(POMirrorButton, local) == 32 && offsetof(POMirrorButton, window) == 60 &&
               offsetof(POMirrorButton, sequence) == 138 && offsetof(POMirrorButton, pressure) == 144,
               "Unexpected window event layout");

typedef struct { uint32_t high, low; } POMirrorProcess;
typedef struct {
    int32_t (*lookup)(pid_t, POMirrorProcess *);
    int32_t (*button)(const POMirrorProcess *, POMirrorButton *);
    int32_t (*position)(CGEventRef, CGPoint);
} POMirrorAPI;

static const POMirrorAPI *mirrorAPI(void) {
    static POMirrorAPI api;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        // Never guess the private record layout on a new major OS.
        NSInteger os = NSProcessInfo.processInfo.operatingSystemVersion.majorVersion;
        if (os != 15 && os != 26 && os != 27) return;
        void *sky = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_LOCAL | RTLD_LAZY);
        void *services = dlopen("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices", RTLD_LOCAL | RTLD_LAZY);
        if (!sky || !services) return;
        api.lookup = dlsym(services, "GetProcessForPID");
        api.button = dlsym(sky, "SLPSPostEventRecordTo");
        api.position = dlsym(sky, "SLEventSetWindowLocation");
    });
    return api.lookup && api.button && api.position ? &api : NULL;
}

static POMirrorButton makeMirrorButton(CGWindowID window, CGRect bounds, CGPoint local,
                                        int16_t sequence, int clicks, BOOL down) {
    POMirrorButton button = {0};
    button.length = sizeof(button);
    button.type = down ? kCGEventLeftMouseDown : kCGEventLeftMouseUp;
    button.routing = 0x10; // Deliver to the named window, even behind another app.
    button.window = window;
    button.desktop = CGPointMake(bounds.origin.x + local.x, bounds.origin.y + local.y);
    button.local = local; // Top left, in points of the full (uncropped) source.
    button.sequence = sequence;
    button.clicks = clicks;
    button.pressure = down ? UINT8_MAX : 0;
    return button;
}

static BOOL postMirrorButton(pid_t pid, POMirrorButton button) {
    const POMirrorAPI *api = mirrorAPI();
    POMirrorProcess process = {0};
    return api && pid > 0 && button.window && api->lookup(pid, &process) == 0 &&
           api->button(&process, &button) == 0;
}

// A targeted pointer move and the following scroll must address the same
// view, even if the real pointer is on another display.
static void stampMirrorPointer(CGEventRef event, pid_t pid, CGWindowID window, CGRect bounds,
                               CGPoint point, const POMirrorAPI *api) {
    CGEventSetLocation(event, CGPointMake(bounds.origin.x + point.x, bounds.origin.y + point.y));
    CGEventSetFlags(event, 0);
    CGEventSetIntegerValueField(event, kCGEventTargetUnixProcessID, pid);
    CGEventSetIntegerValueField(event, (CGEventField)51, window);
    CGEventSetIntegerValueField(event, (CGEventField)52, window);
    CGEventSetIntegerValueField(event, kCGMouseEventWindowUnderMousePointer, window);
    CGEventSetIntegerValueField(event, kCGMouseEventWindowUnderMousePointerThatCanHandleThisEvent, window);
    api->position(event, point);
}

static CGEventRef mirrorHover(pid_t pid, CGWindowID window, CGRect bounds,
                              CGPoint point) CF_RETURNS_RETAINED {
    const POMirrorAPI *api = mirrorAPI();
    if (!api) return NULL;
    CGEventRef hover = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointZero, kCGMouseButtonLeft);
    if (hover) stampMirrorPointer(hover, pid, window, bounds, point, api);
    return hover;
}

// The preview and the Apple window can have very different scales. Round
// the distance travelled across a gesture, not every small movement alone.
static int32_t mirrorScrollPixels(CGFloat delta, CGFloat extent, CGFloat *remainder) {
    if (delta == 0) return 0;
    CGFloat distance = fmax(-extent, fmin(extent, extent * delta + *remainder));
    int32_t pixels = (int32_t)round(distance);
    *remainder = distance - pixels;
    return pixels;
}

static CGEventRef mirrorScroll(pid_t pid, CGWindowID window, CGRect bounds,
                                CGPoint point, int32_t dx, int32_t dy, int phase) CF_RETURNS_RETAINED {
    const POMirrorAPI *api = mirrorAPI();
    if (!api) return NULL;
    CGEventRef event = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 2, dy, dx);
    if (!event) return NULL;
    stampMirrorPointer(event, pid, window, bounds, point, api);
    CGEventSetIntegerValueField(event, kCGScrollWheelEventIsContinuous, 1);
    CGEventSetIntegerValueField(event, kCGScrollWheelEventScrollPhase, MAX(0, phase));
    CGEventSetIntegerValueField(event, kCGScrollWheelEventPointDeltaAxis1, dy);
    CGEventSetIntegerValueField(event, kCGScrollWheelEventPointDeltaAxis2, dx);
    return event;
}
