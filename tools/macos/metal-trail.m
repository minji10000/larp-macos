// metal-trail: keeps, for every Metal 4 command buffer D3DMetal fills, its compute work in order
// (pipeline, threads a group, the groups or, for an indirect dispatch, the record's address and
// the three words there), and prints the trail of a commit the card ends with a hang or a page
// fault, with the indirect records read again then. Nothing is changed. LARP_METAL_TRAIL=1.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <crt_externs.h>
#import <objc/runtime.h>
#import <os/lock.h>
#import <pthread.h>

typedef struct {
    int kind; // 1 direct, 2 indirect, 3 buffer copy, 4 barrier, 5 new compute encoder, 6 render encoder
    void *pipeline;
    uint32_t threads;
    uint32_t groups[3];
    uint64_t address;
    uint32_t seen[3]; // the record when encoded
    int readable;
    uint32_t stamp;   // 1 + the timestamp entry written here, 0 for none
} Op;

@interface TBuffer : NSObject {
  @public
    Op *ops;
    int count, room;
}
@end
@implementation TBuffer
- (void)dealloc { free(ops); }
@end

@interface TEncoder : NSObject {
  @public
    TBuffer *buffer;
    void *pipeline;
}
@end
@implementation TEncoder
@end

@interface TRange : NSObject {
  @public
    uint64_t from, to;
    __weak id<MTLBuffer> buffer;
}
@end
@implementation TRange
@end

#define HEAP 4096
#define HEAPS 32
#define ENTRIES (HEAP * HEAPS)
static id<MTL4CounterHeap> heaps[HEAPS];
static unsigned long long next_entry;
static double tick_ns = 1.0;
static int stamps_on;
static uint32_t entry(void) { return (uint32_t)(__sync_fetch_and_add(&next_entry, 1) % ENTRIES); }
static char buffer_key, encoder_key, pending_key;
static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
static NSMutableArray<TRange *> *ranges;
static IMP was_compute, was_render, was_render_options, was_begin, was_begin_options, was_commit, was_commit_options, was_set,
    was_dispatch, was_indirect, was_copy, was_q, was_e, was_new_a, was_heap_a, was_heap_b, was_new_heap;
static long commits, failures;

static void hook(Class c, SEL sel, IMP ours, IMP *was) {
    Method m = class_getInstanceMethod(c, sel);
    if (!m) return;
    *was = method_getImplementation(m);
    IMP replaced = class_replaceMethod(c, sel, ours, method_getTypeEncoding(m));
    if (replaced) *was = replaced;
}

static void note_buffer(id<MTLBuffer> b) {
    if (!b) return;
    TRange *r = [TRange new];
    r->from = b.gpuAddress;
    r->to = r->from + b.length;
    r->buffer = b;
    os_unfair_lock_lock(&lock);
    [ranges addObject:r];
    if (ranges.count % 4096 == 0) {
        // Drop the buffers that are gone.
        NSIndexSet *gone = [ranges indexesOfObjectsPassingTest:^BOOL(TRange *x, NSUInteger i, BOOL *stop) { return x->buffer == nil; }];
        [ranges removeObjectsAtIndexes:gone];
    }
    os_unfair_lock_unlock(&lock);
}

// The three words at `address`, if a buffer the CPU can read holds it.
static int record_at(uint64_t address, uint32_t out[3]) {
    id<MTLBuffer> found = nil;
    uint64_t from = 0;
    static TRange *last[8];
    os_unfair_lock_lock(&lock);
    for (int i = 0; i < 8 && !found; i++) {
        TRange *r = last[i];
        if (r && address >= r->from && address + 12 <= r->to) {
            found = r->buffer;
            from = r->from;
        }
    }
    if (!found) {
        for (TRange *r in ranges.reverseObjectEnumerator) {
            if (address >= r->from && address + 12 <= r->to) {
                found = r->buffer;
                from = r->from;
                if (found) {
                    static int turn;
                    last[turn++ % 8] = r;
                    break;
                }
            }
        }
    }
    os_unfair_lock_unlock(&lock);
    if (!found || found.storageMode == MTLStorageModePrivate) return found ? -1 : 0;
    const void *contents = found.contents;
    if (!contents) return -1;
    memcpy(out, (const char *)contents + (address - from), 12);
    return 1;
}

static TBuffer *buffer_of(id cb) {
    TBuffer *b = objc_getAssociatedObject(cb, &buffer_key);
    if (!b) {
        b = [TBuffer new];
        objc_setAssociatedObject(cb, &buffer_key, b, OBJC_ASSOCIATION_RETAIN);
    }
    return b;
}
static void push(TBuffer *b, Op op) {
    if (!b) return;
    if (b->count == b->room) {
        b->room = b->room ? b->room * 2 : 256;
        b->ops = realloc(b->ops, sizeof(Op) * b->room);
    }
    b->ops[b->count++] = op;
}
static TEncoder *of(id encoder) { return objc_getAssociatedObject(encoder, &encoder_key); }

static void my_set(id encoder, SEL sel, id state) {
    TEncoder *e = of(encoder);
    if (e) e->pipeline = (__bridge void *)state;
    ((void (*)(id, SEL, id))was_set)(encoder, sel, state);
}
static void my_dispatch(id encoder, SEL sel, MTLSize groups, MTLSize threads) {
    TEncoder *e = of(encoder);
    if (e) push(e->buffer, (Op){.kind = 1, .pipeline = e->pipeline, .threads = (uint32_t)(threads.width * threads.height * threads.depth), .groups = {(uint32_t)groups.width, (uint32_t)groups.height, (uint32_t)groups.depth}});
    ((void (*)(id, SEL, MTLSize, MTLSize))was_dispatch)(encoder, sel, groups, threads);
}
static void my_indirect(id encoder, SEL sel, MTLGPUAddress buffer, MTLSize threads) {
    TEncoder *e = of(encoder);
    if (e) {
        Op op = {.kind = 2, .pipeline = e->pipeline, .threads = (uint32_t)(threads.width * threads.height * threads.depth), .address = buffer};
        op.readable = record_at(buffer, op.seen);
        push(e->buffer, op);
    }
    ((void (*)(id, SEL, MTLGPUAddress, MTLSize))was_indirect)(encoder, sel, buffer, threads);
}
static void my_copy(id encoder, SEL sel, id from, NSUInteger at, id to, NSUInteger to_at, NSUInteger size) {
    TEncoder *e = of(encoder);
    if (e) push(e->buffer, (Op){.kind = 3, .address = ((id<MTLBuffer>)to).gpuAddress + to_at, .groups = {(uint32_t)size, 0, 0}});
    ((void (*)(id, SEL, id, NSUInteger, id, NSUInteger, NSUInteger))was_copy)(encoder, sel, from, at, to, to_at, size);
}
static void my_q(id encoder, SEL sel, NSUInteger after, NSUInteger before, NSUInteger vis) {
    TEncoder *e = of(encoder);
    if (e) push(e->buffer, (Op){.kind = 4, .groups = {(uint32_t)after, (uint32_t)before, 1}});
    ((void (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))was_q)(encoder, sel, after, before, vis);
}
static void my_e(id encoder, SEL sel, NSUInteger after, NSUInteger before, NSUInteger vis) {
    TEncoder *e = of(encoder);
    ((void (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))was_e)(encoder, sel, after, before, vis);
    uint32_t stamp = 0;
    if (e && stamps_on) {
        // Behind D3DMetal's own barrier: when the work ahead of it was done.
        uint32_t at = entry();
        [(id<MTL4ComputeCommandEncoder>)encoder writeTimestampWithGranularity:MTL4TimestampGranularityPrecise intoHeap:heaps[at / HEAP] atIndex:at % HEAP];
        stamp = at + 1;
    }
    if (e) push(e->buffer, (Op){.kind = 4, .groups = {(uint32_t)after, (uint32_t)before, 0}, .stamp = stamp});
}

static id my_compute(id cb, SEL sel) {
    uint32_t stamp = 0;
    if (stamps_on) {
        uint32_t at = entry();
        [(id<MTL4CommandBuffer>)cb writeTimestampIntoHeap:heaps[at / HEAP] atIndex:at % HEAP];
        stamp = at + 1;
    }
    id encoder = ((id (*)(id, SEL))was_compute)(cb, sel);
    if (encoder) {
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            Class c = object_getClass(encoder);
            hook(c, @selector(setComputePipelineState:), (IMP)my_set, &was_set);
            hook(c, @selector(dispatchThreadgroups:threadsPerThreadgroup:), (IMP)my_dispatch, &was_dispatch);
            hook(c, @selector(dispatchThreadgroupsWithIndirectBuffer:threadsPerThreadgroup:), (IMP)my_indirect, &was_indirect);
            hook(c, @selector(copyFromBuffer:sourceOffset:toBuffer:destinationOffset:size:), (IMP)my_copy, &was_copy);
            hook(c, @selector(barrierAfterQueueStages:beforeStages:visibilityOptions:), (IMP)my_q, &was_q);
            hook(c, @selector(barrierAfterEncoderStages:beforeEncoderStages:visibilityOptions:), (IMP)my_e, &was_e);
        });
        TEncoder *e = [TEncoder new];
        e->buffer = buffer_of(cb);
        objc_setAssociatedObject(encoder, &encoder_key, e, OBJC_ASSOCIATION_RETAIN);
        push(e->buffer, (Op){.kind = 5, .stamp = stamp});
    }
    return encoder;
}
static id my_render(id cb, SEL sel, id d) {
    push(buffer_of(cb), (Op){.kind = 6});
    return ((id (*)(id, SEL, id))was_render)(cb, sel, d);
}
static id my_render_options(id cb, SEL sel, id d, NSUInteger options) {
    push(buffer_of(cb), (Op){.kind = 6});
    return ((id (*)(id, SEL, id, NSUInteger))was_render_options)(cb, sel, d, options);
}
static void my_begin(id cb, SEL sel, id allocator) {
    buffer_of(cb)->count = 0;
    ((void (*)(id, SEL, id))was_begin)(cb, sel, allocator);
}
static void my_begin_options(id cb, SEL sel, id allocator, id options) {
    buffer_of(cb)->count = 0;
    ((void (*)(id, SEL, id, id))was_begin_options)(cb, sel, allocator, options);
}

// When entry `stamp - 1` was written, in microseconds from `began`; -1 if the card did not write
// it inside the commit's time.
static double reached(uint32_t stamp, double began, double ended) {
    if (!stamp) return -2;
    uint32_t at = stamp - 1;
    NSData *d = [heaps[at / HEAP] resolveCounterRange:NSMakeRange(at % HEAP, 1)];
    if (d.length < sizeof(MTL4TimestampHeapEntry)) return -1;
    double t = (double)((const MTL4TimestampHeapEntry *)d.bytes)->timestamp * tick_ns / 1e9;
    if (t < began - 0.25 || t > ended + 0.25) return -1;
    return (t - began) * 1e6;
}

static void failed(NSData *trail, NSError *error, double began, double ended) {
    NSString *why = error.description;
    BOOL hang = [why containsString:@"ErrorHang"], fault = [why containsString:@"ErrorPageFault"];
    if (!hang && !fault) return;
    long n = __sync_add_and_fetch(&failures, 1);
    if (n > 12) return;
    const Op *ops = trail.bytes;
    int count = (int)(trail.length / sizeof(Op));
    NSMutableString *text = [NSMutableString stringWithFormat:@"metal-trail: failure %ld, a commit ended with a %s after %.0f ms on the card; its %d records in order:\n", n, hang ? "hang" : "page fault", (ended - began) * 1e3, count];
    int renders = 0;
    for (int i = 0; i < count; i++) {
        const Op *o = &ops[i];
        if (o->kind == 6) { renders++; continue; }
        if (renders) { [text appendFormat:@"metal-trail:   (%d render passes)\n", renders]; renders = 0; }
        switch (o->kind) {
        case 1:
            [text appendFormat:@"metal-trail:   dispatch  %p %4u threads a group, %ux%ux%u groups\n", o->pipeline, o->threads, o->groups[0], o->groups[1], o->groups[2]];
            break;
        case 2: {
            uint32_t now[3] = {0, 0, 0};
            int readable = record_at(o->address, now);
            [text appendFormat:@"metal-trail:   INDIRECT  %p %4u threads a group, record at %#llx: ", o->pipeline, o->threads, o->address];
            if (o->readable == 1) [text appendFormat:@"when encoded %u x %u x %u; ", o->seen[0], o->seen[1], o->seen[2]];
            else [text appendFormat:@"when encoded %s; ", o->readable ? "not readable" : "in no buffer known"];
            if (readable == 1) [text appendFormat:@"now %u x %u x %u\n", now[0], now[1], now[2]];
            else [text appendString:@"now not readable\n"];
            break;
        }
        case 3: [text appendFormat:@"metal-trail:   copy      %u bytes to %#llx\n", o->groups[0], o->address]; break;
        case 4: {
            double at = reached(o->stamp, began, ended);
            [text appendFormat:@"metal-trail:   barrier   %s: after %x before %x", o->groups[2] ? "queue" : "encoder", o->groups[0], o->groups[1]];
            if (at >= 0) [text appendFormat:@"; the work before it was done at %.0f us\n", at];
            else if (at == -1) [text appendString:@"; THE WORK BEFORE IT WAS NOT DONE\n"];
            else [text appendString:@"\n"];
            break;
        }
        case 5: {
            double at = reached(o->stamp, began, ended);
            if (at >= 0) [text appendFormat:@"metal-trail:   -- compute encoder, made at %.0f us\n", at];
            else [text appendFormat:@"metal-trail:   -- compute encoder%s\n", at == -1 ? ", its timestamp not written" : ""];
            break;
        }
        }
    }
    if (renders) [text appendFormat:@"metal-trail:   (%d render passes)\n", renders];
    fputs(text.UTF8String, stderr);
}

static MTL4CommitOptions *committing(const id<MTL4CommandBuffer> *buffers, NSUInteger count, MTL4CommitOptions *options) {
    NSMutableData *trail = [NSMutableData new];
    for (NSUInteger i = 0; i < count; i++) {
        TBuffer *b = objc_getAssociatedObject(buffers[i], &buffer_key);
        if (b && b->count) [trail appendBytes:b->ops length:sizeof(Op) * b->count];
    }
    __sync_add_and_fetch(&commits, 1);
    if (!options) options = [MTL4CommitOptions new];
    NSMutableArray *pending = objc_getAssociatedObject(options, &pending_key);
    if (!pending) {
        pending = [NSMutableArray new];
        objc_setAssociatedObject(options, &pending_key, pending, OBJC_ASSOCIATION_RETAIN);
        [options addFeedbackHandler:^(id<MTL4CommitFeedback> feedback) {
            NSData *first = nil;
            @synchronized(pending) {
                if (pending.count) {
                    first = pending[0];
                    [pending removeObjectAtIndex:0];
                }
            }
            if (feedback.error && first) failed(first, feedback.error, feedback.GPUStartTime, feedback.GPUEndTime);
        }];
    }
    @synchronized(pending) {
        [pending addObject:trail];
    }
    return options;
}
static void my_commit(id queue, SEL sel, const id<MTL4CommandBuffer> *buffers, NSUInteger count) {
    MTL4CommitOptions *options = committing(buffers, count, nil);
    if (was_commit_options) {
        ((void (*)(id, SEL, const id<MTL4CommandBuffer> *, NSUInteger, id))was_commit_options)(queue, @selector(commit:count:options:), buffers, count, options);
    } else {
        ((void (*)(id, SEL, const id<MTL4CommandBuffer> *, NSUInteger))was_commit)(queue, sel, buffers, count);
    }
}
static void my_commit_options(id queue, SEL sel, const id<MTL4CommandBuffer> *buffers, NSUInteger count, MTL4CommitOptions *options) {
    options = committing(buffers, count, options);
    ((void (*)(id, SEL, const id<MTL4CommandBuffer> *, NSUInteger, id))was_commit_options)(queue, sel, buffers, count, options);
}

static id my_new_a(id device, SEL sel, NSUInteger length, NSUInteger options) {
    id b = ((id (*)(id, SEL, NSUInteger, NSUInteger))was_new_a)(device, sel, length, options);
    note_buffer(b);
    return b;
}
static id my_heap_a(id heap, SEL sel, NSUInteger length, NSUInteger options) {
    id b = ((id (*)(id, SEL, NSUInteger, NSUInteger))was_heap_a)(heap, sel, length, options);
    note_buffer(b);
    return b;
}
static id my_heap_b(id heap, SEL sel, NSUInteger length, NSUInteger options, NSUInteger offset) {
    id b = ((id (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))was_heap_b)(heap, sel, length, options, offset);
    note_buffer(b);
    return b;
}
static id my_new_heap(id device, SEL sel, id descriptor) {
    id heap = ((id (*)(id, SEL, id))was_new_heap)(device, sel, descriptor);
    if (heap) {
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            Class c = object_getClass(heap);
            hook(c, @selector(newBufferWithLength:options:), (IMP)my_heap_a, &was_heap_a);
            hook(c, @selector(newBufferWithLength:options:offset:), (IMP)my_heap_b, &was_heap_b);
        });
    }
    return heap;
}

static void *begin(void *unused);
__attribute__((constructor)) static void start(void) {
    const char *on = getenv("LARP_METAL_TRAIL");
    if (!on || !*on) return;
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
}

static void *begin(void *unused) {
    (void)unused;
    // After the program's own start, so that nothing of Metal is made before Wine is up.
    sleep(1);
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        ranges = [NSMutableArray new];
        Class dc = object_getClass(device);
        hook(dc, @selector(newBufferWithLength:options:), (IMP)my_new_a, &was_new_a);
        hook(dc, @selector(newHeapWithDescriptor:), (IMP)my_new_heap, &was_new_heap);
        MTL4CounterHeapDescriptor *hd = [MTL4CounterHeapDescriptor new];
        hd.type = MTL4CounterHeapTypeTimestamp;
        hd.count = HEAP;
        stamps_on = 1;
        fprintf(stderr, "metal-trail: making %d timestamp heaps\n", HEAPS);
        for (int h = 0; h < HEAPS; h++) {
            NSError *error = nil;
            heaps[h] = [device newCounterHeapWithDescriptor:hd error:&error];
            if (!heaps[h]) {
                if (stamps_on) fprintf(stderr, "metal-trail: no heap %d: %s\n", h, error.localizedDescription.UTF8String);
                stamps_on = 0;
            }
        }
        fprintf(stderr, "metal-trail: timestamps %s\n", stamps_on ? "on" : "off");
        uint64_t frequency = [device queryTimestampFrequency];
        if (frequency) tick_ns = 1e9 / (double)frequency;
        id<MTL4CommandQueue> queue = [device newMTL4CommandQueue];
        id<MTL4CommandBuffer> cb = [device newCommandBuffer];
        Class qc = object_getClass(queue), bc = object_getClass(cb);
        hook(bc, @selector(beginCommandBufferWithAllocator:), (IMP)my_begin, &was_begin);
        hook(bc, @selector(beginCommandBufferWithAllocator:options:), (IMP)my_begin_options, &was_begin_options);
        hook(bc, @selector(computeCommandEncoder), (IMP)my_compute, &was_compute);
        hook(bc, @selector(renderCommandEncoderWithDescriptor:), (IMP)my_render, &was_render);
        hook(bc, @selector(renderCommandEncoderWithDescriptor:options:), (IMP)my_render_options, &was_render_options);
        hook(qc, @selector(commit:count:options:), (IMP)my_commit_options, &was_commit_options);
        hook(qc, @selector(commit:count:), (IMP)my_commit, &was_commit);
        fprintf(stderr, "metal-trail: on (%s, %s, %s)\n", class_getName(dc), class_getName(qc), class_getName(bc));
    }
    return NULL;
}
