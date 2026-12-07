// metal-serial: every Metal 4 pass D3DMetal makes waits for all the work sent to its queue before
// it, as D3D12 runs a queue: a consumer barrier after every stage at each encoder's start, and
// every stage in the barriers D3DMetal itself asks for. LARP_METAL_SERIAL=1.
// LARP_METAL_SERIAL=each also puts a barrier behind every dispatch inside a compute encoder
// (dispatch, blit and structure stages before the same): Metal 4 may run an encoder's
// dispatches at once unless a barrier stands between them, D3DMetal makes those barriers of
// D3D12's, and the console's lists name none (its card runs a list in order).
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <crt_externs.h>
#import <objc/message.h>
#import <objc/runtime.h>
#import <pthread.h>

#define COMPUTE_STAGES (MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure)
#define RENDER_STAGES (MTLStageVertex | MTLStageFragment | MTLStageTile | MTLStageObject | MTLStageMesh)
#define EVERY_STAGE (COMPUTE_STAGES | RENDER_STAGES)

static IMP was_compute, was_render, was_render_options, was_cq, was_rq, was_dispatch, was_indirect;
static long widened, added, behind;
// (Read by the card's threads, set once at the start or by `follow` while the title runs.)
static volatile int widen = 1, add = 1, each = 0;
// LARP_METAL_SERIAL_FILE=<file>: the modes are the words of this file (`add`, `widen`, `each`;
// none of them: nothing is added), read twice a second, to change them in a running title.
static const char *file;

static void hook(Class c, SEL sel, IMP ours, IMP *was) {
    Method m = class_getInstanceMethod(c, sel);
    if (!m) return;
    *was = method_getImplementation(m);
    IMP replaced = class_replaceMethod(c, sel, ours, method_getTypeEncoding(m));
    if (replaced) *was = replaced;
}

static void my_cq(id encoder, SEL sel, NSUInteger after, NSUInteger before, NSUInteger vis) {
    if (widen && (after & EVERY_STAGE) != EVERY_STAGE) { after |= EVERY_STAGE; widened++; }
    ((void (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))was_cq)(encoder, sel, after, before, vis);
}
static void my_rq(id encoder, SEL sel, NSUInteger after, NSUInteger before, NSUInteger vis) {
    if (widen && (after & EVERY_STAGE) != EVERY_STAGE) { after |= EVERY_STAGE; widened++; }
    ((void (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))was_rq)(encoder, sel, after, before, vis);
}

// A barrier inside the encoder, behind the dispatch just encoded.
static void behind_it(id encoder) {
    ((void (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))objc_msgSend)(
        encoder, @selector(barrierAfterEncoderStages:beforeEncoderStages:visibilityOptions:), COMPUTE_STAGES, COMPUTE_STAGES, MTL4VisibilityOptionDevice);
    behind++;
}
static void my_dispatch(id encoder, SEL sel, MTLSize groups, MTLSize threads) {
    ((void (*)(id, SEL, MTLSize, MTLSize))was_dispatch)(encoder, sel, groups, threads);
    if (each) behind_it(encoder);
}
static void my_indirect(id encoder, SEL sel, MTLGPUAddress buffer, MTLSize threads) {
    ((void (*)(id, SEL, MTLGPUAddress, MTLSize))was_indirect)(encoder, sel, buffer, threads);
    if (each) behind_it(encoder);
}

// The modes the file names now.
static void *follow(void *unused) {
    (void)unused;
    int last = -1;
    for (;;) {
        char text[256] = "";
        FILE *f = fopen(file, "r");
        if (f) { size_t n = fread(text, 1, sizeof text - 1, f); text[n] = 0; fclose(f); }
        int a = strstr(text, "add") != NULL, w = strstr(text, "widen") != NULL, e = strstr(text, "each") != NULL;
        int now = a | w << 1 | e << 2;
        if (now != last) {
            add = a; widen = w; each = e;
            fprintf(stderr, "metal-serial: from the file:%s%s%s%s\n", a ? " add" : "", w ? " widen" : "", e ? " each" : "", now ? "" : " nothing");
            last = now;
        }
        usleep(500000);
    }
    return NULL;
}

static id my_compute(id cb, SEL sel) {
    id encoder = ((id (*)(id, SEL))was_compute)(cb, sel);
    if (encoder) {
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            hook(object_getClass(encoder), @selector(barrierAfterQueueStages:beforeStages:visibilityOptions:), (IMP)my_cq, &was_cq);
            if (each || file) {
                hook(object_getClass(encoder), @selector(dispatchThreadgroups:threadsPerThreadgroup:), (IMP)my_dispatch, &was_dispatch);
                hook(object_getClass(encoder), @selector(dispatchThreadgroupsWithIndirectBuffer:threadsPerThreadgroup:), (IMP)my_indirect, &was_indirect);
            }
        });
        if (add && was_cq) {
            ((void (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))was_cq)(encoder, @selector(barrierAfterQueueStages:beforeStages:visibilityOptions:), EVERY_STAGE, COMPUTE_STAGES, MTL4VisibilityOptionDevice);
            added++;
        }
    }
    return encoder;
}
static void rendering(id encoder) {
    if (!encoder) return;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        hook(object_getClass(encoder), @selector(barrierAfterQueueStages:beforeStages:visibilityOptions:), (IMP)my_rq, &was_rq);
    });
    if (add && was_rq) {
        ((void (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))was_rq)(encoder, @selector(barrierAfterQueueStages:beforeStages:visibilityOptions:), EVERY_STAGE, RENDER_STAGES, MTL4VisibilityOptionDevice);
        added++;
    }
}
static id my_render(id cb, SEL sel, id d) {
    id encoder = ((id (*)(id, SEL, id))was_render)(cb, sel, d);
    rendering(encoder);
    return encoder;
}
static id my_render_options(id cb, SEL sel, id d, NSUInteger options) {
    id encoder = ((id (*)(id, SEL, id, NSUInteger))was_render_options)(cb, sel, d, options);
    rendering(encoder);
    return encoder;
}

static void *begin(void *unused) {
    (void)unused;
    sleep(1);
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        id<MTL4CommandBuffer> cb = [device newCommandBuffer];
        Class bc = object_getClass(cb);
        hook(bc, @selector(computeCommandEncoder), (IMP)my_compute, &was_compute);
        hook(bc, @selector(renderCommandEncoderWithDescriptor:), (IMP)my_render, &was_render);
        hook(bc, @selector(renderCommandEncoderWithDescriptor:options:), (IMP)my_render_options, &was_render_options);
        fprintf(stderr, "metal-serial: on (%s): %s%s\n", class_getName(bc), add ? "a barrier after every stage at each encoder's start; " : "", widen ? "every stage in D3DMetal's queue barriers" : "");
    }
    for (;;) {
        sleep(20);
        fprintf(stderr, "metal-serial: %ld barriers added, %ld widened, %ld behind dispatches\n", added, widened, behind);
    }
    return NULL;
}

__attribute__((constructor)) static void start(void) {
    const char *on = getenv("LARP_METAL_SERIAL");
    file = getenv("LARP_METAL_SERIAL_FILE");
    if (file && !*file) file = NULL;
    if (!file && (!on || !*on || !strcmp(on, "0"))) return;
    if (file) add = widen = 0;
    else if (!strcmp(on, "widen")) add = 0;
    else if (!strcmp(on, "add")) widen = 0;
    else if (!strcmp(on, "each")) each = 1;
    int argc = *_NSGetArgc();
    char **argv = *_NSGetArgv();
    int ours = 0;
    for (int i = 0; i < argc && !ours; i++) {
        size_t n = strlen(argv[i]);
        ours = n >= 8 && !strcasecmp(argv[i] + n - 8, "larp.exe");
    }
    if (!ours) return;
    pthread_t thread;
    if (pthread_create(&thread, NULL, begin, NULL) == 0) pthread_detach(thread);
    if (file && pthread_create(&thread, NULL, follow, NULL) == 0) pthread_detach(thread);
}
