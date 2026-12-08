// Where the Apple GPU's time goes under D3DMetal (macOS, docs/macos.md): the time each kind of
// work takes on the card, summed by what it is. Loaded into the Wine process that runs larp.exe
// with DYLD_INSERT_LIBRARIES when LARP_METAL_PROFILE names a file (`tools/macos/larp.sh`);
// built for x86_64, as that process is (`tools/macos/env.sh`).
//
// Why here: the layer's own sums of the card's time (`LARP_CARD_TIMES`) are made of D3D12
// timestamp queries, which D3DMetal 4.0 beta 3 answers with zeros, and a title run with them
// stood still on an M4 Max. Xcode's Metal System Trace attached to the running title gives the
// card's time by channel (compute, vertex, fragment) and no more: passes have no names in a
// trace that was not there from the start.
//
// How: D3DMetal 4 drives the card through Metal 4 (`MTL4CommandQueue`, its command buffers and
// their encoders; with D3DM_MTL4=0 it does not, and nothing is measured here). Metal 4 writes
// the card's timestamp into a counter heap where it is asked to, so:
//   a compute encoder (Metal 4's holds dispatches, copies and acceleration structure builds
//   alike) is begun behind a timestamp of its command buffer and ended ahead of another, and
//   asks for one of its own whenever the work recorded into it becomes another kind:
//   dispatches of another pipeline, copies of another form, builds or refits. Each stretch
//   between two of them goes to the sum of its kind;
//   a render encoder asks for one before and after its vertex stages and before and after its
//   fragment stages (a tile-based card runs them apart), and each of the two times goes to the
//   sum of the encoder's targets (count, size, formats).
// The timestamps are read when the card says the commit they were in is done (a feedback
// handler on the commit), and only those inside the commit's own time on the card are used.
//
// What the card does with them, measured on an M4 Max under macOS 27.2 with dispatches of a
// heavy and a light kernel (6.5 ms and under 0.1 ms each): it runs a command buffer's compute
// encoders at the same time when nothing orders them, so that the time between two timestamps
// holds other encoders' work; a timestamp at an encoder's very start is written late, after the
// first dispatch; and a command buffer's own timestamps wait for all work before them. With a
// barrier at each encoder's start behind all the queue's earlier work, the command buffer's
// timestamps around the encoders gave 19.9 and 6.7 ms for three heavy dispatches and a light
// one and for one heavy one, and those inside an encoder, behind a barrier each, the time of
// the dispatches before them. So that is what is done here: every compute encoder begins
// behind such a barrier, and every change of kind inside one is behind a barrier too. The card
// loses the overlap it has in a plain run: a profiled run is slower, and its sums are for
// comparing kinds of work with each other, not for adding up to a plain run's frame.
//
// Compute pipelines are numbered as they are first set (`P12`); the table at the report's end
// gives each one's threads per group and how many groups its dispatches asked for, which is
// what tells which of the layer's programs it is. With LARP_NAME_THREADS=1 it also gives the
// name of the thread that asked for the pipeline, which the layer then names after the
// title's program (`[compute <hash>]`).
//
// LARP_METAL_PROFILE=<file>: the report, written again every two seconds: the sums since the
// start, or since the last time a file `<file>.reset` was made (it is taken away when seen).
// A commit the card ends with a page fault or a hang is written to standard error with its
// work in order (`failed_commit`): the first stretch without an end is where the card stopped.
// Only the process whose command line names larp.exe (LARP_METAL_COMPILE_FOR) is touched.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <objc/message.h>
#import <objc/runtime.h>
#include <crt_externs.h>
#include <mach/mach_time.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

// A counter heap holds 4,096 timestamps at most (an M4 Max, macOS 27.2): this many heaps are
// used in turn, far more entries than the card has not yet answered for.
enum { HEAP = 4096, HEAPS = 32, ENTRIES = HEAP * HEAPS };

// What a compute encoder's work can be, besides the dispatches of a pipeline.
enum { DISPATCH, COPY_BUFFER, COPY_TEXTURE, COPY_BUFFER_TEXTURE, COPY_TEXTURE_BUFFER, ACCEL_BUILD, ACCEL_REFIT, ACCEL_OTHER, OTHER, KINDS };
static NSString *const kind_names[KINDS] = {
    @"", @"copies   buffer to buffer", @"copies   texture to texture", @"copies   buffer to texture",
    @"copies   texture to buffer", @"accel    builds", @"accel    refits", @"accel    copies and sizes",
    @"other    fills and mipmaps",
};

@interface LPPipeline : NSObject {
  @public
    unsigned number;
    NSString *key, *label;
    unsigned long threads[3];
    unsigned long long dispatches, groups, indirect;
}
@end
@implementation LPPipeline
@end

// One stretch between two timestamps of the heap.
@interface LPStretch : NSObject {
  @public
    NSString *key;
    NSUInteger from, to;
    unsigned operations;
    // Its last dispatch: threads per group, and the groups (0: indirect).
    unsigned long threads[3], groups[3];
    LPPipeline *pipeline;
}
@end
@implementation LPStretch
@end

// A command buffer's stretches since it was begun.
@interface LPBuffer : NSObject {
  @public
    NSMutableArray<LPStretch *> *stretches;
}
@end
@implementation LPBuffer
@end

// An encoder being recorded into: the stretch that is open.
@interface LPEncoder : NSObject {
  @public
    LPBuffer *buffer;
    __unsafe_unretained id command_buffer;
    NSString *key;
    NSUInteger from, fragment_from;
    unsigned operations;
    // The pipeline set, and the one the open stretch's dispatches run.
    LPPipeline *pipeline, *running;
    unsigned long threads[3], groups[3];
}
@end
@implementation LPEncoder
@end

@interface LPSum : NSObject {
  @public
    unsigned long long stretches, operations, ticks, longest;
}
@end
@implementation LPSum
@end

static id<MTLDevice> device;
static id<MTL4CounterHeap> heaps[HEAPS];
static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
static NSMutableDictionary<NSString *, LPSum *> *sums;
static NSMutableDictionary<NSValue *, LPPipeline *> *pipelines;
static unsigned long long next_entry, unanswered, commits, commit_ticks;
static char buffer_key, encoder_key, pending_key;
static const char *report_path;
static double tick_ns = 1.0;

static NSUInteger entry(void) { return __sync_fetch_and_add(&next_entry, 1) % ENTRIES; }

static void close_stretch(LPEncoder *e, NSUInteger at) {
    if (!e->key) return;
    LPStretch *s = [LPStretch new];
    s->key = e->key;
    s->from = e->from;
    s->to = at;
    s->operations = e->operations;
    if ([e->key hasPrefix:@"compute"]) {
        s->pipeline = e->running;
        memcpy(s->threads, e->threads, sizeof s->threads);
        memcpy(s->groups, e->groups, sizeof s->groups);
    }
    [e->buffer->stretches addObject:s];
}

static const MTLStages COMPUTE_STAGES = MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure;

// A compute encoder is about to record work of `kind`: a timestamp where the kind changes,
// behind a barrier that lets the work before it finish first. The first work of an encoder
// counts from the command buffer's timestamp ahead of the encoder.
__attribute__((used)) void lp_work(id encoder, long kind) {
    LPEncoder *e = objc_getAssociatedObject(encoder, &encoder_key);
    if (!e) return;
    NSString *key = kind == DISPATCH ? (e->pipeline ? e->pipeline->key : @"compute  (no pipeline set)") : kind_names[kind];
    if (key == e->key) {
        e->operations++;
        return;
    }
    if (e->key) {
        id<MTL4ComputeCommandEncoder> compute = encoder;
        NSUInteger at = entry();
        [compute barrierAfterEncoderStages:COMPUTE_STAGES
                       beforeEncoderStages:COMPUTE_STAGES
                         visibilityOptions:MTL4VisibilityOptionNone];
        [compute writeTimestampWithGranularity:MTL4TimestampGranularityPrecise intoHeap:heaps[at / HEAP] atIndex:at % HEAP];
        close_stretch(e, at);
        e->from = at;
    }
    e->key = key;
    e->running = kind == DISPATCH ? e->pipeline : nil;
    e->operations = 1;
}

// The original implementations.
static IMP was_begin, was_begin_options, was_compute, was_render, was_render_options, was_commit, was_commit_options,
    was_set_pipeline, was_dispatch, was_dispatch_indirect, was_compute_end, was_render_end;

// Puts `ours` in place of `sel` on `c` alone (a method `c` inherits is added to it); `was` has
// what was there before `ours` can be called.
static void hook(Class c, SEL sel, IMP ours, IMP *was) {
    Method m = class_getInstanceMethod(c, sel);
    if (!m) return;
    *was = method_getImplementation(m);
    IMP replaced = class_replaceMethod(c, sel, ours, method_getTypeEncoding(m));
    if (replaced) *was = replaced;
}

// A method whose arguments are passed on untouched after `lp_work(self, kind)`: the copies and
// builds come in many forms, some with structures on the stack.
#define WORK(name, kind)                                                                                               \
    __attribute__((used)) static IMP was_##name;                                                                       \
    __attribute__((naked)) static void my_##name(void) {                                                               \
        __asm__ volatile("pushq %rdi; pushq %rsi; pushq %rdx; pushq %rcx; pushq %r8; pushq %r9; subq $8, %rsp;"        \
                         "movq $" #kind ", %rsi; callq _lp_work;"                                                      \
                         "addq $8, %rsp; popq %r9; popq %r8; popq %rcx; popq %rdx; popq %rsi; popq %rdi;"              \
                         "jmpq *_was_" #name "(%rip)");                                                                \
    }
WORK(copy_buffer, 1)
WORK(copy_texture_a, 2)
WORK(copy_texture_b, 2)
WORK(copy_texture_c, 2)
WORK(copy_buffer_texture_a, 3)
WORK(copy_buffer_texture_b, 3)
WORK(copy_texture_buffer_a, 4)
WORK(copy_texture_buffer_b, 4)
WORK(build, 5)
WORK(refit_a, 6)
WORK(refit_b, 6)
WORK(accel_copy, 7)
WORK(accel_compact, 7)
WORK(accel_size, 7)
WORK(fill, 8)
WORK(mipmaps, 8)
WORK(dispatch_threads, 0)
WORK(dispatch_threads_indirect, 0)

// A compute pipeline is named as it is made, after the thread that asks for it: with
// LARP_NAME_THREADS=1 the layer names that thread after the title's program
// (`[compute <hash>]`), and D3DMetal compiles on the thread that calls it.
static NSMapTable *made_names;
static IMP was_c4, was_c4_linked, was_c3, was_fn;
static void made_one(id pipeline) {
    if (!pipeline) return;
    char thread[64] = "";
    pthread_getname_np(pthread_self(), thread, sizeof thread);
    if (!*thread) return;
    os_unfair_lock_lock(&lock);
    [made_names setObject:@(thread) forKey:pipeline];
    os_unfair_lock_unlock(&lock);
}
static id my_c4(id compiler, SEL sel, id d, id task, NSError **error) {
    id p = ((id (*)(id, SEL, id, id, NSError **))was_c4)(compiler, sel, d, task, error);
    made_one(p);
    return p;
}
static id my_c4_linked(id compiler, SEL sel, id d, id linking, id task, NSError **error) {
    id p = ((id (*)(id, SEL, id, id, id, NSError **))was_c4_linked)(compiler, sel, d, linking, task, error);
    made_one(p);
    return p;
}
static id my_c3(id device, SEL sel, id d, NSUInteger options, id *reflection, NSError **error) {
    id p = ((id (*)(id, SEL, id, NSUInteger, id *, NSError **))was_c3)(device, sel, d, options, reflection, error);
    made_one(p);
    return p;
}
static id my_fn(id device, SEL sel, id function, NSError **error) {
    id p = ((id (*)(id, SEL, id, NSError **))was_fn)(device, sel, function, error);
    made_one(p);
    return p;
}

static void my_set_pipeline(id encoder, SEL sel, id<MTLComputePipelineState> state) {
    LPEncoder *e = objc_getAssociatedObject(encoder, &encoder_key);
    if (e && state) {
        NSValue *at = [NSValue valueWithPointer:(__bridge void *)state];
        os_unfair_lock_lock(&lock);
        LPPipeline *p = pipelines[at];
        if (!p) {
            p = [LPPipeline new];
            p->number = (unsigned)pipelines.count + 1;
            p->key = [NSString stringWithFormat:@"compute  P%u", p->number];
            p->label = [[made_names objectForKey:state] copy] ?: [state.label copy];
            pipelines[at] = p;
        }
        os_unfair_lock_unlock(&lock);
        e->pipeline = p;
    }
    ((void (*)(id, SEL, id))was_set_pipeline)(encoder, sel, state);
}

static void dispatched(id encoder, const MTLSize *groups, MTLSize threads) {
    LPEncoder *e = objc_getAssociatedObject(encoder, &encoder_key);
    if (e && e->pipeline) {
        LPPipeline *p = e->pipeline;
        os_unfair_lock_lock(&lock);
        p->threads[0] = threads.width, p->threads[1] = threads.height, p->threads[2] = threads.depth;
        p->dispatches++;
        if (groups) p->groups += groups->width * groups->height * groups->depth;
        else p->indirect++;
        os_unfair_lock_unlock(&lock);
    }
    lp_work(encoder, DISPATCH);
    if (e) {
        e->threads[0] = threads.width, e->threads[1] = threads.height, e->threads[2] = threads.depth;
        e->groups[0] = groups ? groups->width : 0, e->groups[1] = groups ? groups->height : 0;
        e->groups[2] = groups ? groups->depth : 0;
    }
}
static void my_dispatch(id encoder, SEL sel, MTLSize groups, MTLSize threads) {
    dispatched(encoder, &groups, threads);
    ((void (*)(id, SEL, MTLSize, MTLSize))was_dispatch)(encoder, sel, groups, threads);
}
static void my_dispatch_indirect(id encoder, SEL sel, MTLGPUAddress buffer, MTLSize threads) {
    dispatched(encoder, NULL, threads);
    ((void (*)(id, SEL, MTLGPUAddress, MTLSize))was_dispatch_indirect)(encoder, sel, buffer, threads);
}

static void my_compute_end(id encoder, SEL sel) {
    ((void (*)(id, SEL))was_compute_end)(encoder, sel);
    LPEncoder *e = objc_getAssociatedObject(encoder, &encoder_key);
    if (e && e->key) {
        NSUInteger at = entry();
        [(id<MTL4CommandBuffer>)e->command_buffer writeTimestampIntoHeap:heaps[at / HEAP] atIndex:at % HEAP];
        close_stretch(e, at);
        e->key = nil;
    }
}

static void my_render_end(id encoder, SEL sel) {
    LPEncoder *e = objc_getAssociatedObject(encoder, &encoder_key);
    if (e && e->key) {
        id<MTL4RenderCommandEncoder> render = encoder;
        NSUInteger vertex = entry(), fragment = entry();
        [render writeTimestampWithGranularity:MTL4TimestampGranularityRelaxed
                                   afterStage:MTLRenderStageVertex
                                     intoHeap:heaps[vertex / HEAP]
                                      atIndex:vertex % HEAP];
        [render writeTimestampWithGranularity:MTL4TimestampGranularityRelaxed
                                   afterStage:MTLRenderStageFragment
                                     intoHeap:heaps[fragment / HEAP]
                                      atIndex:fragment % HEAP];
        NSString *targets = e->key;
        e->key = [@"render   vertex   " stringByAppendingString:targets];
        close_stretch(e, vertex);
        e->key = [@"render   fragment " stringByAppendingString:targets];
        e->from = e->fragment_from;
        close_stretch(e, fragment);
        e->key = nil;
    }
    ((void (*)(id, SEL))was_render_end)(encoder, sel);
}

static LPBuffer *buffer_of(id cb) {
    LPBuffer *b = objc_getAssociatedObject(cb, &buffer_key);
    if (!b) {
        b = [LPBuffer new];
        b->stretches = [NSMutableArray new];
        objc_setAssociatedObject(cb, &buffer_key, b, OBJC_ASSOCIATION_RETAIN);
    }
    return b;
}

static void hook_compute_class(Class c) {
    hook(c, @selector(setComputePipelineState:), (IMP)my_set_pipeline, &was_set_pipeline);
    hook(c, @selector(dispatchThreadgroups:threadsPerThreadgroup:), (IMP)my_dispatch, &was_dispatch);
    hook(c, @selector(dispatchThreadgroupsWithIndirectBuffer:threadsPerThreadgroup:), (IMP)my_dispatch_indirect,
         &was_dispatch_indirect);
    hook(c, @selector(dispatchThreads:threadsPerThreadgroup:), (IMP)my_dispatch_threads, &was_dispatch_threads);
    hook(c, @selector(dispatchThreadsWithIndirectBuffer:), (IMP)my_dispatch_threads_indirect, &was_dispatch_threads_indirect);
    hook(c, @selector(copyFromBuffer:sourceOffset:toBuffer:destinationOffset:size:), (IMP)my_copy_buffer, &was_copy_buffer);
    hook(c, @selector(copyFromTexture:toTexture:), (IMP)my_copy_texture_a, &was_copy_texture_a);
    hook(c, @selector(copyFromTexture:sourceSlice:sourceLevel:toTexture:destinationSlice:destinationLevel:sliceCount:levelCount:),
         (IMP)my_copy_texture_b, &was_copy_texture_b);
    hook(c,
         @selector(copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:sourceSize:toTexture:destinationSlice:destinationLevel:destinationOrigin:),
         (IMP)my_copy_texture_c, &was_copy_texture_c);
    hook(c,
         @selector(copyFromBuffer:sourceOffset:sourceBytesPerRow:sourceBytesPerImage:sourceSize:toTexture:destinationSlice:destinationLevel:destinationOrigin:),
         (IMP)my_copy_buffer_texture_a, &was_copy_buffer_texture_a);
    hook(c,
         @selector(copyFromBuffer:sourceOffset:sourceBytesPerRow:sourceBytesPerImage:sourceSize:toTexture:destinationSlice:destinationLevel:destinationOrigin:options:),
         (IMP)my_copy_buffer_texture_b, &was_copy_buffer_texture_b);
    hook(c,
         @selector(copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:sourceSize:toBuffer:destinationOffset:destinationBytesPerRow:destinationBytesPerImage:),
         (IMP)my_copy_texture_buffer_a, &was_copy_texture_buffer_a);
    hook(c,
         @selector(copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:sourceSize:toBuffer:destinationOffset:destinationBytesPerRow:destinationBytesPerImage:options:),
         (IMP)my_copy_texture_buffer_b, &was_copy_texture_buffer_b);
    hook(c, @selector(buildAccelerationStructure:descriptor:scratchBuffer:), (IMP)my_build, &was_build);
    hook(c, @selector(refitAccelerationStructure:descriptor:destination:scratchBuffer:), (IMP)my_refit_a, &was_refit_a);
    hook(c, @selector(refitAccelerationStructure:descriptor:destination:scratchBuffer:options:), (IMP)my_refit_b, &was_refit_b);
    hook(c, @selector(copyAccelerationStructure:toAccelerationStructure:), (IMP)my_accel_copy, &was_accel_copy);
    hook(c, @selector(copyAndCompactAccelerationStructure:toAccelerationStructure:), (IMP)my_accel_compact, &was_accel_compact);
    hook(c, @selector(writeCompactedAccelerationStructureSize:toBuffer:), (IMP)my_accel_size, &was_accel_size);
    hook(c, @selector(fillBuffer:range:value:), (IMP)my_fill, &was_fill);
    hook(c, @selector(generateMipmapsForTexture:), (IMP)my_mipmaps, &was_mipmaps);
    hook(c, @selector(endEncoding), (IMP)my_compute_end, &was_compute_end);
    fprintf(stderr, "metal-profile: compute encoders are %s\n", class_getName(c));
}

static id my_compute(id cb, SEL sel) {
    NSUInteger at = entry();
    [(id<MTL4CommandBuffer>)cb writeTimestampIntoHeap:heaps[at / HEAP] atIndex:at % HEAP];
    id encoder = ((id (*)(id, SEL))was_compute)(cb, sel);
    if (encoder) {
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            hook_compute_class(object_getClass(encoder));
        });
        LPEncoder *e = [LPEncoder new];
        e->buffer = buffer_of(cb);
        e->command_buffer = cb;
        e->from = at;
        [(id<MTL4ComputeCommandEncoder>)encoder barrierAfterQueueStages:MTLStageAll
                                                           beforeStages:COMPUTE_STAGES
                                                      visibilityOptions:MTL4VisibilityOptionNone];
        objc_setAssociatedObject(encoder, &encoder_key, e, OBJC_ASSOCIATION_RETAIN);
    }
    return encoder;
}

static void began_render(id cb, id encoder, MTL4RenderPassDescriptor *d) {
    if (!encoder) return;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        hook(object_getClass(encoder), @selector(endEncoding), (IMP)my_render_end, &was_render_end);
        fprintf(stderr, "metal-profile: render encoders are %s\n", class_getName(object_getClass(encoder)));
    });
    LPEncoder *e = [LPEncoder new];
    e->buffer = buffer_of(cb);
    unsigned colors = 0;
    id<MTLTexture> size = nil;
    NSMutableString *formats = [NSMutableString new];
    for (NSUInteger i = 0; i < 8; i++) {
        id<MTLTexture> texture = d.colorAttachments[i].texture;
        if (!texture) continue;
        colors++;
        size = size ?: texture;
        [formats appendFormat:@"%s%lu", formats.length ? "," : "", (unsigned long)texture.pixelFormat];
    }
    id<MTLTexture> depth = d.depthAttachment.texture;
    size = size ?: depth;
    e->key = [NSString stringWithFormat:@"%u colours %lux%lu x%lu [%@] depth %lu", colors, (unsigned long)size.width,
                                        (unsigned long)size.height, (unsigned long)size.sampleCount, formats,
                                        (unsigned long)depth.pixelFormat];
    e->from = entry();
    e->fragment_from = entry();
    id<MTL4RenderCommandEncoder> render = encoder;
    // Before any draw: the time each stage begins.
    [render writeTimestampWithGranularity:MTL4TimestampGranularityRelaxed
                               afterStage:MTLRenderStageVertex
                                 intoHeap:heaps[e->from / HEAP]
                                  atIndex:e->from % HEAP];
    [render writeTimestampWithGranularity:MTL4TimestampGranularityRelaxed
                               afterStage:MTLRenderStageFragment
                                 intoHeap:heaps[e->fragment_from / HEAP]
                                  atIndex:e->fragment_from % HEAP];
    objc_setAssociatedObject(encoder, &encoder_key, e, OBJC_ASSOCIATION_RETAIN);
}
static id my_render(id cb, SEL sel, MTL4RenderPassDescriptor *d) {
    id encoder = ((id (*)(id, SEL, id))was_render)(cb, sel, d);
    began_render(cb, encoder, d);
    return encoder;
}
static id my_render_options(id cb, SEL sel, MTL4RenderPassDescriptor *d, MTL4RenderEncoderOptions options) {
    id encoder = ((id (*)(id, SEL, id, MTL4RenderEncoderOptions))was_render_options)(cb, sel, d, options);
    began_render(cb, encoder, d);
    return encoder;
}

static void my_begin(id cb, SEL sel, id allocator) {
    [buffer_of(cb)->stretches removeAllObjects];
    ((void (*)(id, SEL, id))was_begin)(cb, sel, allocator);
}
static void my_begin_options(id cb, SEL sel, id allocator, id options) {
    [buffer_of(cb)->stretches removeAllObjects];
    ((void (*)(id, SEL, id, id))was_begin_options)(cb, sel, allocator, options);
}

// A commit the card ended with a fault or a hang (docs/macos.md, 7.1): its work in order, with
// what each stretch took, to standard error. Every compute encoder and every change of kind
// stands behind a barrier here, so the first stretch without an end is where the card stopped.
static void failed_commit(NSArray<LPStretch *> *stretches, NSError *error, NSData *__strong *data, const NSUInteger *low,
                          uint64_t least, uint64_t most) {
    static int said;
    NSString *text = error.description;
    BOOL fault = [text containsString:@"PageFault"], hang = [text containsString:@"ErrorHang"];
    if (!(fault || hang) || __sync_fetch_and_add(&said, 1) >= 24) return;
    NSMutableString *out = [NSMutableString new];
    [out appendFormat:@"metal-profile: a commit of %lu stretches ended with %s; its work in order:\n",
                      (unsigned long)stretches.count, fault ? "a page fault" : "a hang"];
    BOOL stopped = NO;
    NSUInteger shown = 0;
    for (LPStretch *s in stretches) {
        uint64_t ends[2] = {0, 0};
        for (int end = 0; end < 2; end++) {
            NSUInteger at = end ? s->to : s->from, h = at / HEAP, i = at % HEAP - low[h];
            const MTL4TimestampHeapEntry *t = data[h].bytes;
            if ((i + 1) * sizeof *t <= data[h].length) ends[end] = t[i].timestamp;
        }
        BOOL began = ends[0] >= least && ends[0] <= most, ended = ends[1] >= least && ends[1] <= most && ends[1] >= ends[0];
        // All of it would be thousands of lines: the stretches around the first without an end.
        BOOL first = !stopped && !ended;
        if (first) stopped = YES;
        if (!first && (shown >= 40 || (ended && !stopped && stretches.count > 60))) continue;
        shown++;
        NSString *took = ended && began ? [NSString stringWithFormat:@"%.0f us", (double)(ends[1] - ends[0]) * tick_ns / 1e3]
                                        : began ? @"no end" : @"no start";
        [out appendFormat:@"metal-profile:   %s%@ x%u, %@", first ? "THE FIRST WITHOUT AN END: " : "", s->key, s->operations, took];
        if (s->pipeline) {
            [out appendFormat:@"; last dispatch %lux%lux%lu groups of %lux%lux%lu threads; the pipeline so far: %llu dispatches, "
                              @"%llu indirect, %llu groups",
                              s->groups[0], s->groups[1], s->groups[2], s->threads[0], s->threads[1], s->threads[2],
                              s->pipeline->dispatches, s->pipeline->indirect, s->pipeline->groups];
        }
        [out appendString:@"\n"];
    }
    fputs(out.UTF8String, stderr);
}

// The card is done with a commit, which it ran from `began` to `ended` (seconds of the
// timestamps' clock): its stretches' timestamps are in the heaps.
static void answered(NSArray<LPStretch *> *stretches, double began, double ended, NSError *error) {
    os_unfair_lock_lock(&lock);
    commits++;
    if (ended > began) commit_ticks += (unsigned long long)((ended - began) * 1e9 / tick_ns);
    os_unfair_lock_unlock(&lock);
    if (!stretches.count) return;
    // What a timestamp of this commit lies between, with room for the clocks' rounding.
    uint64_t least = began > 1 ? (uint64_t)((began - 0.25) * 1e9 / tick_ns) : 0;
    uint64_t most = ended > 1 ? (uint64_t)((ended + 0.25) * 1e9 / tick_ns) : UINT64_MAX;
    // One read of each heap, of the range the commit's entries lie in.
    NSUInteger low[HEAPS], high[HEAPS];
    for (int h = 0; h < HEAPS; h++) low[h] = HEAP, high[h] = 0;
    for (LPStretch *s in stretches) {
        for (int end = 0; end < 2; end++) {
            NSUInteger at = end ? s->to : s->from, h = at / HEAP;
            low[h] = MIN(low[h], at % HEAP), high[h] = MAX(high[h], at % HEAP);
        }
    }
    NSData *data[HEAPS];
    for (int h = 0; h < HEAPS; h++) {
        data[h] = low[h] <= high[h] ? [heaps[h] resolveCounterRange:NSMakeRange(low[h], high[h] - low[h] + 1)] : nil;
    }
    if (error) failed_commit(stretches, error, data, low, least, most);
    os_unfair_lock_lock(&lock);
    for (LPStretch *s in stretches) {
        uint64_t ends[2] = {0, 0};
        for (int end = 0; end < 2; end++) {
            NSUInteger at = end ? s->to : s->from, h = at / HEAP, i = at % HEAP - low[h];
            const MTL4TimestampHeapEntry *t = data[h].bytes;
            if ((i + 1) * sizeof *t <= data[h].length) ends[end] = t[i].timestamp;
        }
        uint64_t from = ends[0], to = ends[1];
        // An entry the card did not write: what an earlier turn of the heaps left there.
        if (from < least || to > most || to < from) {
            unanswered++;
            continue;
        }
        LPSum *sum = sums[s->key];
        if (!sum) sums[s->key] = sum = [LPSum new];
        sum->stretches++;
        sum->operations += s->operations;
        sum->ticks += to - from;
        if (to - from > sum->longest) sum->longest = to - from;
    }
    os_unfair_lock_unlock(&lock);
}

// The stretches of the buffers of a commit go to the commit's options, where the handler added
// to them once finds them: one list a commit, the oldest first, whether D3DMetal makes its
// options anew for each commit or keeps them.
static MTL4CommitOptions *committing(const id<MTL4CommandBuffer> *buffers, NSUInteger count, MTL4CommitOptions *options) {
    NSMutableArray<LPStretch *> *stretches = [NSMutableArray new];
    for (NSUInteger i = 0; i < count; i++) {
        LPBuffer *b = objc_getAssociatedObject(buffers[i], &buffer_key);
        if (!b) continue;
        [stretches addObjectsFromArray:b->stretches];
        [b->stretches removeAllObjects];
    }
    if (!options) {
        if (!stretches.count) return nil;
        options = [MTL4CommitOptions new];
    }
    NSMutableArray *pending = objc_getAssociatedObject(options, &pending_key);
    if (!pending) {
        pending = [NSMutableArray new];
        objc_setAssociatedObject(options, &pending_key, pending, OBJC_ASSOCIATION_RETAIN);
        [options addFeedbackHandler:^(id<MTL4CommitFeedback> feedback) {
            NSArray *first = nil;
            @synchronized(pending) {
                if (pending.count) {
                    first = pending[0];
                    [pending removeObjectAtIndex:0];
                }
            }
            answered(first, feedback.GPUStartTime, feedback.GPUEndTime, feedback.error);
        }];
    }
    @synchronized(pending) {
        [pending addObject:stretches];
    }
    return options;
}
static void my_commit(id queue, SEL sel, const id<MTL4CommandBuffer> *buffers, NSUInteger count) {
    MTL4CommitOptions *options = committing(buffers, count, nil);
    if (options && was_commit_options) {
        ((void (*)(id, SEL, const id<MTL4CommandBuffer> *, NSUInteger, id))was_commit_options)(
            queue, @selector(commit:count:options:), buffers, count, options);
    } else {
        ((void (*)(id, SEL, const id<MTL4CommandBuffer> *, NSUInteger))was_commit)(queue, sel, buffers, count);
    }
}
static void my_commit_options(id queue, SEL sel, const id<MTL4CommandBuffer> *buffers, NSUInteger count, MTL4CommitOptions *options) {
    options = committing(buffers, count, options);
    ((void (*)(id, SEL, const id<MTL4CommandBuffer> *, NSUInteger, id))was_commit_options)(queue, sel, buffers, count, options);
}

static void *report(void *unused) {
    (void)unused;
    mach_timebase_info_data_t base;
    mach_timebase_info(&base);
    uint64_t since = mach_absolute_time();
    char reset_path[2048];
    snprintf(reset_path, sizeof reset_path, "%s.reset", report_path);
    for (;;) {
        sleep(2);
        @autoreleasepool {
            if (access(reset_path, F_OK) == 0) {
                unlink(reset_path);
                os_unfair_lock_lock(&lock);
                [sums removeAllObjects];
                for (LPPipeline *p in pipelines.allValues) p->dispatches = p->groups = p->indirect = 0;
                unanswered = commits = commit_ticks = 0;
                os_unfair_lock_unlock(&lock);
                since = mach_absolute_time();
                continue;
            }
            double seconds = (double)(mach_absolute_time() - since) * base.numer / base.denom / 1e9;
            NSMutableString *out = [NSMutableString new];
            os_unfair_lock_lock(&lock);
            NSArray<NSString *> *keys = [sums keysSortedByValueUsingComparator:^(LPSum *a, LPSum *b) {
                return a->ticks > b->ticks ? NSOrderedAscending : a->ticks < b->ticks ? NSOrderedDescending : NSOrderedSame;
            }];
            NSArray<NSString *> *groups = @[@"compute", @"copies", @"accel", @"other", @"render   vertex", @"render   fragment"];
            NSMutableString *totals = [NSMutableString new];
            for (NSString *group in groups) {
                double ms = 0;
                for (NSString *key in keys) {
                    if ([key hasPrefix:group]) ms += sums[key]->ticks * tick_ns / 1e6;
                }
                [totals appendFormat:@"%s%@ %.1f", totals.length ? ", " : "", group, ms / seconds];
            }
            [out appendFormat:@"the card's time by kind of work over %.1f s, in ms a second: %@ (%.1f commits a second, "
                              @"%.1f ms a second from their first work to their last; stretches the card gave no time "
                              @"for %llu; a timestamp is %.3f ns)\n",
                              seconds, totals, commits / seconds, commit_ticks * tick_ns / 1e6 / seconds, unanswered, tick_ns];
            [out appendString:@"   ms/s stretches/s operations/s   mean us  longest us   what\n"];
            for (NSString *key in keys) {
                LPSum *sum = sums[key];
                [out appendFormat:@"%7.2f %11.1f %12.1f %9.1f %11.1f   %@\n", sum->ticks * tick_ns / 1e6 / seconds,
                                  sum->stretches / seconds, sum->operations / seconds,
                                  sum->ticks * tick_ns / 1e3 / sum->stretches, sum->longest * tick_ns / 1e3, key];
            }
            [out appendString:@"compute pipelines: number, threads per group, dispatches/s, of them indirect/s, mean groups "
                              @"of a direct dispatch, label\n"];
            NSArray<LPPipeline *> *all = [pipelines.allValues sortedArrayUsingComparator:^(LPPipeline *a, LPPipeline *b) {
                return a->number < b->number ? NSOrderedAscending : NSOrderedDescending;
            }];
            for (LPPipeline *p in all) {
                if (!p->dispatches) continue;
                unsigned long long direct = p->dispatches - p->indirect;
                [out appendFormat:@"P%u %lux%lux%lu %.1f %.1f %.0f %@\n", p->number, p->threads[0], p->threads[1],
                                  p->threads[2], p->dispatches / seconds, p->indirect / seconds,
                                  direct ? (double)p->groups / direct : 0.0, p->label ?: @""];
            }
            os_unfair_lock_unlock(&lock);
            [out writeToFile:@(report_path) atomically:YES encoding:NSUTF8StringEncoding error:NULL];
        }
    }
    return NULL;
}

static void *begin(void *unused) {
    (void)unused;
    // After the program's own start, so that nothing of Metal is made before Wine is up.
    sleep(1);
    @autoreleasepool {
        device = MTLCreateSystemDefaultDevice();
        if (![device respondsToSelector:@selector(newMTL4CommandQueue)]) {
            fprintf(stderr, "metal-profile: this Metal has no Metal 4\n");
            return NULL;
        }
        MTL4CounterHeapDescriptor *d = [MTL4CounterHeapDescriptor new];
        d.type = MTL4CounterHeapTypeTimestamp;
        d.count = HEAP;
        for (int h = 0; h < HEAPS; h++) {
            NSError *error = nil;
            heaps[h] = [device newCounterHeapWithDescriptor:d error:&error];
            if (!heaps[h]) {
                fprintf(stderr, "metal-profile: no counter heap: %s\n", error.localizedDescription.UTF8String);
                return NULL;
            }
        }
        uint64_t frequency = [device queryTimestampFrequency];
        if (frequency) tick_ns = 1e9 / (double)frequency;
        sums = [NSMutableDictionary new];
        pipelines = [NSMutableDictionary new];
        // The classes D3DMetal's queue and command buffers are objects of: those of this
        // device's own. The encoders' are taken from the first of each that is made.
        id<MTL4CommandQueue> queue = [device newMTL4CommandQueue];
        id<MTL4CommandBuffer> cb = [device newCommandBuffer];
        Class queue_class = object_getClass(queue), buffer_class = object_getClass(cb);
        hook(buffer_class, @selector(beginCommandBufferWithAllocator:), (IMP)my_begin, &was_begin);
        hook(buffer_class, @selector(beginCommandBufferWithAllocator:options:), (IMP)my_begin_options, &was_begin_options);
        hook(buffer_class, @selector(computeCommandEncoder), (IMP)my_compute, &was_compute);
        hook(buffer_class, @selector(renderCommandEncoderWithDescriptor:), (IMP)my_render, &was_render);
        hook(buffer_class, @selector(renderCommandEncoderWithDescriptor:options:), (IMP)my_render_options, &was_render_options);
        hook(queue_class, @selector(commit:count:options:), (IMP)my_commit_options, &was_commit_options);
        hook(queue_class, @selector(commit:count:), (IMP)my_commit, &was_commit);
        made_names = [NSMapTable mapTableWithKeyOptions:NSPointerFunctionsWeakMemory | NSPointerFunctionsObjectPointerPersonality
                                           valueOptions:NSPointerFunctionsStrongMemory];
        Class device_class = object_getClass(device);
        hook(device_class, @selector(newComputePipelineStateWithDescriptor:options:reflection:error:), (IMP)my_c3, &was_c3);
        hook(device_class, @selector(newComputePipelineStateWithFunction:error:), (IMP)my_fn, &was_fn);
        id<MTL4Compiler> compiler = [device newCompilerWithDescriptor:[MTL4CompilerDescriptor new] error:NULL];
        if (compiler) {
            Class compiler_class = object_getClass(compiler);
            hook(compiler_class, @selector(newComputePipelineStateWithDescriptor:compilerTaskOptions:error:), (IMP)my_c4, &was_c4);
            hook(compiler_class, @selector(newComputePipelineStateWithDescriptor:dynamicLinkingDescriptor:compilerTaskOptions:error:),
                 (IMP)my_c4_linked, &was_c4_linked);
        }
        fprintf(stderr,
                "metal-profile: %s, %s commits %s; %d timestamps of %.3f ns in turn; the report goes to %s\n",
                device.name.UTF8String, class_getName(queue_class), class_getName(buffer_class), ENTRIES, tick_ns,
                report_path);
    }
    return report(NULL);
}

__attribute__((constructor)) static void start(void) {
    report_path = getenv("LARP_METAL_PROFILE");
    if (!report_path || !*report_path) return;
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
    if (pthread_create(&thread, NULL, begin, NULL) == 0) pthread_detach(thread);
}
