// Standalone macOS 14+ probe. Run via scripts/metal-latency.
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <Metal/Metal.h>

@interface Probe : NSObject <CAMetalDisplayLinkDelegate>
@property CAMetalLayer *layer;
@property id<MTLCommandQueue> queue;
@property double input;
@property int count;
@property BOOL immediate;
@property BOOL fixedSchedule;
@property BOOL pending;
@end

@implementation Probe
- (void)draw:(CAMetalDisplayLinkUpdate *)update {
    if (!self.input) return;
    double input = self.input, callback = CACurrentMediaTime();
    id<CAMetalDrawable> drawable = update ? update.drawable : self.layer.nextDrawable;
    if (!drawable) {
        fprintf(stderr, "No drawable for update %d\n", self.count + 1);
        exit(1);
    }
    self.input = 0;
    int index = ++self.count;
    double deadline = update.targetTimestamp, target = update.targetPresentationTimestamp;
    id<MTLCommandBuffer> buffer = [self.queue commandBuffer];
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = drawable.texture;
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    pass.colorAttachments[0].clearColor = MTLClearColorMake(0.1, 0.1, index % 2 ? 0.13 : 0.15, 1);
    [[buffer renderCommandEncoderWithDescriptor:pass] endEncoding];

    // Either callback may arrive first. Read the timestamps after both.
    dispatch_group_t done = dispatch_group_create();
    dispatch_group_enter(done);
    dispatch_group_enter(done);
    __block double gpu, shown, present;
    [drawable addPresentedHandler:^(id<MTLDrawable> d) {
        shown = d.presentedTime;
        dispatch_group_leave(done);
    }];
    [buffer addCompletedHandler:^(id<MTLCommandBuffer> b) {
        if (b.status != MTLCommandBufferStatusCompleted) abort();
        gpu = b.GPUEndTime;
        dispatch_group_leave(done);
    }];
    [buffer addScheduledHandler:^(id<MTLCommandBuffer> b) {
        present = CACurrentMediaTime();
        [drawable present];
    }];
    double submit = CACurrentMediaTime();
    [buffer commit];
    dispatch_group_notify(done, dispatch_get_main_queue(), ^{
        printf("%d,%.9f,%.9f,%.9f,%.9f,%.9f,%.9f,%.9f,%.9f\n",
               index, input, callback, submit, present, gpu, shown, deadline, target);
        fflush(stdout);
        if (index == 68) exit(0);
        if (self.fixedSchedule) {
            self.pending = NO;
            return;
        }
        // Vary phase across a 60 Hz interval. Only one change in flight.
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (20 + index * 7 % 17) * NSEC_PER_MSEC),
                       dispatch_get_main_queue(), ^{ [self change]; });
    });
}

- (void)change {
    self.input = CACurrentMediaTime();
    if (self.immediate) [self draw:nil];
}

- (void)tick:(CADisplayLink *)link {
    [self draw:nil];
}

- (void)metalDisplayLink:(CAMetalDisplayLink *)link needsUpdate:(CAMetalDisplayLinkUpdate *)update {
    [self draw:update];
}
@end

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        if (argc != 2) return 2;
        BOOL unsynced = !strcmp(argv[1], "unsynced");
        BOOL compare = unsynced || !strcmp(argv[1], "synced");
        if (!compare && strcmp(argv[1], "1") && strcmp(argv[1], "2") &&
            strcmp(argv[1], "display") && strcmp(argv[1], "direct")) return 2;
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        NSScreen *screen = NSScreen.screens.firstObject;
        if (!screen) return 1;
        // Keep the window on one display even when adjacent screens share an edge.
        NSRect bounds = screen.visibleFrame;
        NSRect rect = NSMakeRect(NSMaxX(bounds) - 12, NSMaxY(bounds) - 12, 12, 12);
        __attribute__((objc_precise_lifetime)) NSWindow *window = [[NSWindow alloc] initWithContentRect:rect styleMask:NSWindowStyleMaskBorderless
                                                      backing:NSBackingStoreBuffered defer:NO];
        window.ignoresMouseEvents = YES;
        window.hasShadow = NO;
        window.level = NSFloatingWindowLevel;
        Probe *probe = [Probe new];
        probe.layer = [CAMetalLayer layer];
        probe.layer.device = MTLCreateSystemDefaultDevice();
        if (unsynced) probe.layer.displaySyncEnabled = NO;
        probe.queue = [probe.layer.device newCommandQueue];
        if (!probe.queue) return 1;
        window.contentView.layer = probe.layer;
        window.contentView.wantsLayer = YES;
        [window orderFrontRegardless];
        probe.layer.contentsScale = screen.backingScaleFactor;
        probe.layer.drawableSize = CGSizeMake(1400 * screen.backingScaleFactor, 900 * screen.backingScaleFactor);

        // Keep the delegate and link alive for the run.
        __attribute__((objc_precise_lifetime)) CAMetalDisplayLink *metal = nil;
        if (compare && probe.layer.displaySyncEnabled == unsynced) return 1;
        fprintf(stderr, "%s on %s, max %ld Hz, display sync %s\n", argv[1],
                screen.localizedName.UTF8String, (long)screen.maximumFramesPerSecond,
                probe.layer.displaySyncEnabled ? "on" : "off");
        if (compare || !strcmp(argv[1], "direct")) {
            probe.immediate = YES;
        } else if (!strcmp(argv[1], "display")) {
            CADisplayLink *link = [screen displayLinkWithTarget:probe selector:@selector(tick:)];
            [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
        } else {
            metal = [[CAMetalDisplayLink alloc] initWithMetalLayer:probe.layer];
            metal.preferredFrameLatency = atoi(argv[1]);
            metal.delegate = probe;
            [metal addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
        }
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            fprintf(stderr, "Timed out after %d submissions\n", probe.count);
            exit(1);
        });
        __attribute__((objc_precise_lifetime)) dispatch_source_t timer = nil;
        if (compare) {
            // Sweep refresh phases without feeding presentation latency into the input schedule.
            probe.fixedSchedule = YES;
            dispatch_time_t start = dispatch_time(DISPATCH_TIME_NOW, 100 * NSEC_PER_MSEC);
            timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, DISPATCH_TIMER_STRICT,
                                           dispatch_get_main_queue());
            dispatch_source_set_timer(timer, start, 79 * NSEC_PER_MSEC, 0);
            dispatch_source_set_event_handler(timer, ^{
                if (probe.count >= 68) return;
                if (probe.pending) {
                    fprintf(stderr, "Update %d overlapped its predecessor. Discard this run.\n", probe.count + 1);
                    exit(1);
                }
                probe.pending = YES;
                [probe change];
            });
            dispatch_activate(timer);
        } else {
            [probe change];
        }
        [NSApp run];
    }
}
