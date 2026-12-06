// Lets Metal compile pipelines on every core while the layer makes its host pipelines (macOS,
// docs/macos.md). Loaded into the Wine process that runs larp.exe with DYLD_INSERT_LIBRARIES
// (`tools/macos/larp.sh`); built for x86_64, as that process is (`tools/macos/env.sh`).
//
// Why: the layer makes the title's tens of thousands of host pipelines on a dozen worker
// threads. Under D3DMetal each of those ends in Metal's own compiler, and Metal lets only a
// few compilations run at once unless the device's `shouldMaximizeConcurrentCompilation` is
// set: in a sample of a first run on an M4 Max, 12 of 16 workers stood in
// `MTLCompilerScheduler::buildRequest` waiting for their turn. The system's default device is
// one object for the whole process, so setting the property on it here sets it for D3DMetal's
// device. It is set again whenever it is found cleared.
//
// LARP_METAL_COMPILE: `max` (the default) sets it; `observe` only says what it is and when it
// changes; `off` does nothing. Only the process whose command line names a program this is
// meant for is touched (LARP_METAL_COMPILE_FOR, default `larp.exe`): Wine's server and its
// other helpers make no Metal device for it.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <crt_externs.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static int observe_only;

static void *watch(void *unused) {
    (void)unused;
    // After the program's own start, so that nothing of Metal is made before Wine is up.
    sleep(1);
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device || ![device respondsToSelector:@selector(setShouldMaximizeConcurrentCompilation:)]) {
            fprintf(stderr, "metal-compile: this Metal has no concurrent compilation switch\n");
            return NULL;
        }
        fprintf(stderr, "metal-compile: %s, concurrent compilation %s, at most %lu tasks; %s\n",
                device.name.UTF8String, device.shouldMaximizeConcurrentCompilation ? "maximized" : "not maximized",
                (unsigned long)device.maximumConcurrentCompilationTaskCount,
                observe_only ? "observing" : "maximizing");
        int last = -1;
        unsigned long resets = 0;
        for (;;) {
            int now = device.shouldMaximizeConcurrentCompilation ? 1 : 0;
            if (now != last && last != -1) {
                fprintf(stderr, "metal-compile: concurrent compilation was %s by another (%lu times so far)\n",
                        now ? "maximized" : "cleared", ++resets);
            }
            if (!observe_only && !now) {
                device.shouldMaximizeConcurrentCompilation = YES;
                now = 1;
            }
            last = now;
            usleep(observe_only ? 200000 : 500000);
        }
    }
    return NULL;
}

__attribute__((constructor)) static void start(void) {
    const char *mode = getenv("LARP_METAL_COMPILE");
    if (mode && (!strcmp(mode, "off") || !strcmp(mode, "0"))) return;
    observe_only = mode && !strcmp(mode, "observe");
    const char *wanted = getenv("LARP_METAL_COMPILE_FOR");
    if (!wanted || !*wanted) wanted = "larp.exe";
    int argc = *_NSGetArgc();
    char **argv = *_NSGetArgv();
    int ours = 0;
    for (int i = 0; i < argc && !ours; i++) {
        const char *arg = argv[i];
        size_t n = strlen(arg), w = strlen(wanted);
        ours = n >= w && !strcasecmp(arg + n - w, wanted);
    }
    if (!ours) return;
    pthread_t thread;
    if (pthread_create(&thread, NULL, watch, NULL) == 0) pthread_detach(thread);
}
