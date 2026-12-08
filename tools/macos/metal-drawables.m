// What the window's Metal layer does when D3DMetal asks it for a drawable to present into
// (macOS, docs/macos.md). Loaded into the Wine process that runs larp.exe with
// LARP_INSERT_LIBRARIES (`tools/macos/larp.sh`); built for x86_64, as that process is:
//   clang -arch x86_64 -dynamiclib -fobjc-arc -O2 -framework QuartzCore -framework Metal \
//       -framework Foundation -o target/macos/liblarp-metal-drawables.dylib tools/macos/metal-drawables.m
//
// Why: a present is `-[CAMetalLayer nextDrawable]`, a blit and `presentDrawable:`. A layer
// has two or three drawables, and with the display's sync on each one presented is held until
// a refresh shows it; `nextDrawable` then waits for one to come back, for a second at most,
// and gives none after that. A title that presents faster than the display takes pictures
// (frame generation: several presents to one of the title's frames) stood in that wait: its
// frame times had one of a second in every other five-second window.
//
// LARP_METAL_DRAWABLES, words with commas between them:
//   observe   (also with no word) only says what the layer is and how long the calls take: every
//             call of 100 ms or more, or that gives no drawable, among the first 40, and a line
//             of sums every 10 s;
//   nosync    sets the layer's displaySyncEnabled to NO when it is first seen: a presented
//             drawable goes to the compositor at once and comes back without waiting for a refresh;
//   sync      sets it to YES;
//   count=2 or count=3  sets maximumDrawableCount;
//   apart=<ms>  a drawable is asked for no sooner than this long after the one before was
//             (the asking thread sleeps the rest): presents are then never closer together.
// Only the process whose command line names larp.exe (LARP_METAL_COMPILE_FOR) is touched.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/message.h>
#import <objc/runtime.h>
#include <crt_externs.h>
#include <mach/mach_time.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static IMP was_next;
static int want_sync = -1, want_count = 0;
static double want_apart_ms;
static uint64_t last_asked;
static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
static unsigned long calls, slow, none, said;
static double sum_ms, longest_ms;
static char seen_key;
static mach_timebase_info_data_t base;

static id my_next(CAMetalLayer *layer, SEL sel) {
    if (!objc_getAssociatedObject(layer, &seen_key)) {
        objc_setAssociatedObject(layer, &seen_key, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        BOOL sync_was = layer.displaySyncEnabled;
        NSUInteger count_was = layer.maximumDrawableCount;
        if (want_sync >= 0) layer.displaySyncEnabled = want_sync ? YES : NO;
        if (want_count) layer.maximumDrawableCount = (NSUInteger)want_count;
        fprintf(stderr,
                "metal-drawables: a layer of %s, %.0fx%.0f, format %lu: display sync %s%s, %lu drawables%s, "
                "a wait for one %s, presents %s a transaction\n",
                class_getName(object_getClass(layer)), layer.drawableSize.width, layer.drawableSize.height,
                (unsigned long)layer.pixelFormat, sync_was ? "on" : "off",
                want_sync >= 0 && (want_sync != 0) != (sync_was != NO) ? (want_sync ? ", now on" : ", now off") : "",
                (unsigned long)count_was, want_count && (NSUInteger)want_count != count_was ? ", now changed" : "",
                layer.allowsNextDrawableTimeout ? "ends after a second" : "has no end",
                layer.presentsWithTransaction ? "with" : "without");
    }
    if (want_apart_ms > 0) {
        // (One thread presents: D3DMetal's queue worker.)
        uint64_t now = mach_absolute_time();
        double since = last_asked ? (double)(now - last_asked) * base.numer / base.denom / 1e6 : want_apart_ms;
        if (since < want_apart_ms) usleep((useconds_t)((want_apart_ms - since) * 1000));
        last_asked = mach_absolute_time();
    }
    uint64_t began = mach_absolute_time();
    id drawable = ((id (*)(id, SEL))was_next)(layer, sel);
    double ms = (double)(mach_absolute_time() - began) * base.numer / base.denom / 1e6;
    os_unfair_lock_lock(&lock);
    calls++;
    sum_ms += ms;
    if (ms > longest_ms) longest_ms = ms;
    int say = 0;
    if (ms >= 100 || !drawable) {
        slow += ms >= 100;
        none += !drawable;
        say = said++ < 40;
    }
    os_unfair_lock_unlock(&lock);
    if (say) fprintf(stderr, "metal-drawables: a drawable asked for took %.0f ms%s\n", ms, drawable ? "" : " and none came");
    return drawable;
}

static void *report(void *unused) {
    (void)unused;
    for (;;) {
        sleep(10);
        os_unfair_lock_lock(&lock);
        unsigned long c = calls, s = slow, n = none;
        double sum = sum_ms, longest = longest_ms;
        calls = slow = none = 0;
        sum_ms = longest_ms = 0;
        os_unfair_lock_unlock(&lock);
        if (c)
            fprintf(stderr, "metal-drawables: in 10 s %lu drawables asked for, %.1f ms each, the longest %.0f ms; %lu took 100 ms or more, %lu times none came\n",
                    c, sum / c, longest, s, n);
    }
    return NULL;
}

__attribute__((constructor)) static void start(void) {
    const char *words = getenv("LARP_METAL_DRAWABLES");
    if (!words) return;
    const char *wanted = getenv("LARP_METAL_COMPILE_FOR");
    if (!wanted || !*wanted) wanted = "larp.exe";
    int argc = *_NSGetArgc();
    char **argv = *_NSGetArgv();
    int ours = 0;
    for (int i = 0; i < argc && !ours; i++) {
        size_t n = strlen(argv[i]), w = strlen(wanted);
        ours = n >= w && !strcasecmp(argv[i] + n - w, wanted);
    }
    if (!ours) return;
    if (strstr(words, "nosync")) want_sync = 0;
    else if (strstr(words, "sync")) want_sync = 1;
    const char *count = strstr(words, "count=");
    if (count) want_count = atoi(count + 6);
    if (want_count != 2 && want_count != 3) want_count = 0;
    const char *apart = strstr(words, "apart=");
    if (apart) want_apart_ms = atof(apart + 6);
    if (want_apart_ms < 0 || want_apart_ms > 100) want_apart_ms = 0;
    mach_timebase_info(&base);
    Method m = class_getInstanceMethod([CAMetalLayer class], @selector(nextDrawable));
    if (!m) {
        fprintf(stderr, "metal-drawables: CAMetalLayer has no nextDrawable here\n");
        return;
    }
    was_next = method_getImplementation(m);
    IMP replaced = class_replaceMethod([CAMetalLayer class], @selector(nextDrawable), (IMP)my_next, method_getTypeEncoding(m));
    if (replaced) was_next = replaced;
    fprintf(stderr, "metal-drawables: on (%s)\n", *words ? words : "observe");
    pthread_t thread;
    if (pthread_create(&thread, NULL, report, NULL) == 0) pthread_detach(thread);
}
