// metal-trail: keeps, for every Metal 4 command buffer D3DMetal fills, its compute work in order
// (pipeline, threads a group, the groups or, for an indirect dispatch, the record's address and
// the three words there; buffer copies, barriers, structure builds), and prints the trail of a
// commit the card ends with a hang or a page fault, with the indirect records read again then.
// Nothing is changed. LARP_METAL_TRAIL=1.
//
// LARP_METAL_TRAIL=each also puts a barrier and a timestamp behind every dispatch and every
// structure build, so that the work of an encoder runs one piece after the other and each says
// when it was done: the first one of a failed commit that did not say so is where the card was
// (`FIRST NOT DONE`). It copies every indirect dispatch's record on the card, right ahead of the
// dispatch, to a buffer the CPU reads (`ON THE CARD`: what the card had, where the record lies
// in memory the CPU cannot read). And every 20 s it says which pipelines' dispatches took
// longest in the commits that went well. That changes the order the card works in, as
// `metal-serial.m`'s `each` does, and costs as much (a third of the frame rate).
//
// A pipeline is named as it is made: by its number, the name of the thread that asked for it and
// its Metal function. The layer names that thread after the title's program (LARP_NAME_THREADS=1:
// `[compute <hash>]`), which D3DMetal compiles on the thread that calls it.
//
// What the card does with the timestamps, measured here (M4 Max, macOS 27.2.1):
// - one behind a dispatch whose indirect record asks for no group is never written, so such a
//   dispatch says nothing either way (`(empty)`);
// - `invalidateCounterRange:` does not clear entries of a heap that commits in flight write to:
//   an entry not written keeps what an earlier turn of the ring left, so a timestamp counts
//   only if it lies in its commit's own time on the card;
// - a commit ended by a page fault often has no times of its own (start and end 0): its
//   timestamps count from a second before the last commit's end;
// - a process has 32 counter heaps of 4,096 entries at most (the 33rd: "too many heaps").
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <crt_externs.h>
#import <objc/runtime.h>
#import <os/lock.h>
#import <pthread.h>

typedef struct {
    int kind; // 1 direct, 2 indirect, 3 buffer copy, 4 barrier, 5 new compute encoder, 6 render encoder, 7 structure
    void *pipeline;
    uint32_t threads;
    uint32_t groups[3];
    uint64_t address;
    uint32_t seen[3]; // the record when encoded
    int readable;
    uint32_t stamp;   // 1 + the timestamp entry written here, 0 for none (for a dispatch: behind it)
    uint32_t logged;  // 1 + the place of `records` an indirect dispatch's record was copied to, 0 for none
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
// The next entry of the ring. (An entry the card does not write keeps what an earlier turn of
// the ring left there: `invalidateCounterRange:` did not clear entries of a heap in use. So a
// timestamp counts only if it lies in its commit's own time, `mine`.)
static uint32_t entry(void) { return (uint32_t)(__sync_fetch_and_add(&next_entry, 1) % ENTRIES); }
// The end of the last commit the card gave times for: a faulted commit has none of its own.
static double latest_end;
static char buffer_key, encoder_key, pending_key;
static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
static NSMutableArray<TRange *> *ranges;
static IMP was_compute, was_render, was_render_options, was_begin, was_begin_options, was_commit, was_commit_options, was_set,
    was_dispatch, was_indirect, was_copy, was_q, was_e, was_new_a, was_heap_a, was_heap_b, was_new_heap;
static long commits, failures;
static int each;
// With `each`: the record of every indirect dispatch as the card had it, copied on the card
// right ahead of the dispatch into this buffer, which the CPU reads (a ring of 16-byte places).
#define RECORDS 65536
static id<MTLBuffer> records;
static unsigned long long next_record;
static NSMapTable *names; // pipeline pointer -> NSString, never dropped
static long made;
static IMP was_c4, was_c4_linked, was_c3, was_fn, was_build, was_refit, was_refit_options, was_copy_structure, was_compact;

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

// The buffer that holds `address`, and where in it.
static id<MTLBuffer> buffer_at(uint64_t address, uint64_t *offset) {
    id<MTLBuffer> found = nil;
    os_unfair_lock_lock(&lock);
    for (TRange *r in ranges.reverseObjectEnumerator) {
        if (address >= r->from && address + 12 <= r->to) {
            found = r->buffer;
            *offset = address - r->from;
            if (found) break;
        }
    }
    os_unfair_lock_unlock(&lock);
    return found;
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
// With `each`: a barrier behind the dispatch just encoded, and when the card passed it.
static uint32_t behind_it(id encoder) {
    if (!each || !was_e) return 0;
    const NSUInteger compute = MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure;
    ((void (*)(id, SEL, NSUInteger, NSUInteger, NSUInteger))was_e)(encoder, @selector(barrierAfterEncoderStages:beforeEncoderStages:visibilityOptions:), compute, compute, MTL4VisibilityOptionDevice);
    if (!stamps_on) return 0;
    uint32_t at = entry();
    [(id<MTL4ComputeCommandEncoder>)encoder writeTimestampWithGranularity:MTL4TimestampGranularityPrecise intoHeap:heaps[at / HEAP] atIndex:at % HEAP];
    return at + 1;
}
static void my_dispatch(id encoder, SEL sel, MTLSize groups, MTLSize threads) {
    TEncoder *e = of(encoder);
    ((void (*)(id, SEL, MTLSize, MTLSize))was_dispatch)(encoder, sel, groups, threads);
    if (e) push(e->buffer, (Op){.kind = 1, .pipeline = e->pipeline, .threads = (uint32_t)(threads.width * threads.height * threads.depth), .groups = {(uint32_t)groups.width, (uint32_t)groups.height, (uint32_t)groups.depth}, .stamp = behind_it(encoder)});
}
static void my_indirect(id encoder, SEL sel, MTLGPUAddress buffer, MTLSize threads) {
    TEncoder *e = of(encoder);
    Op op = {.kind = 2, .pipeline = e ? e->pipeline : NULL, .threads = (uint32_t)(threads.width * threads.height * threads.depth), .address = buffer};
    if (e) op.readable = record_at(buffer, op.seen);
    if (e && each && records && was_copy) {
        uint64_t offset = 0;
        id<MTLBuffer> from = buffer_at(buffer, &offset);
        if (from) {
            uint32_t at = (uint32_t)(__sync_fetch_and_add(&next_record, 1) % RECORDS);
            ((void (*)(id, SEL, id, NSUInteger, id, NSUInteger, NSUInteger))was_copy)(encoder, @selector(copyFromBuffer:sourceOffset:toBuffer:destinationOffset:size:), from, offset, records, at * 16, 12);
            op.logged = at + 1;
        }
    }
    ((void (*)(id, SEL, MTLGPUAddress, MTLSize))was_indirect)(encoder, sel, buffer, threads);
    if (e) {
        op.stamp = behind_it(encoder);
        push(e->buffer, op);
    }
}
// The structures: a build, a refit, a copy (kind 7; groups[0] 0, 1, 2).
static void structure(id encoder, id<MTLAccelerationStructure> s, uint32_t what) {
    TEncoder *e = of(encoder);
    if (e) push(e->buffer, (Op){.kind = 7, .address = s.gpuResourceID._impl, .groups = {what, (uint32_t)s.size, 0}, .stamp = behind_it(encoder)});
}
static void my_build(id encoder, SEL sel, id s, id descriptor, MTL4BufferRange scratch) {
    ((void (*)(id, SEL, id, id, MTL4BufferRange))was_build)(encoder, sel, s, descriptor, scratch);
    structure(encoder, s, 0);
}
static void my_refit(id encoder, SEL sel, id s, id descriptor, id destination, MTL4BufferRange scratch) {
    ((void (*)(id, SEL, id, id, id, MTL4BufferRange))was_refit)(encoder, sel, s, descriptor, destination, scratch);
    structure(encoder, destination ?: s, 1);
}
static void my_refit_options(id encoder, SEL sel, id s, id descriptor, id destination, MTL4BufferRange scratch, NSUInteger options) {
    ((void (*)(id, SEL, id, id, id, MTL4BufferRange, NSUInteger))was_refit_options)(encoder, sel, s, descriptor, destination, scratch, options);
    structure(encoder, destination ?: s, 1);
}
static void my_copy_structure(id encoder, SEL sel, id from, id to) {
    ((void (*)(id, SEL, id, id))was_copy_structure)(encoder, sel, from, to);
    structure(encoder, to, 2);
}
static void my_compact(id encoder, SEL sel, id from, id to) {
    ((void (*)(id, SEL, id, id))was_compact)(encoder, sel, from, to);
    structure(encoder, to, 2);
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
    if (e && stamps_on && !each) {
        // Behind D3DMetal's own barrier: when the work ahead of it was done.
        uint32_t at = entry();
        [(id<MTL4ComputeCommandEncoder>)encoder writeTimestampWithGranularity:MTL4TimestampGranularityPrecise intoHeap:heaps[at / HEAP] atIndex:at % HEAP];
        stamp = at + 1;
    }
    if (e) push(e->buffer, (Op){.kind = 4, .groups = {(uint32_t)after, (uint32_t)before, 0}, .stamp = stamp});
}

static id my_compute(id cb, SEL sel) {
    uint32_t stamp = 0;
    // (With `each` the ring is for the dispatches alone: the card has room for 32 heaps.)
    if (stamps_on && !each) {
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
            hook(c, @selector(buildAccelerationStructure:descriptor:scratchBuffer:), (IMP)my_build, &was_build);
            hook(c, @selector(refitAccelerationStructure:descriptor:destination:scratchBuffer:), (IMP)my_refit, &was_refit);
            hook(c, @selector(refitAccelerationStructure:descriptor:destination:scratchBuffer:options:), (IMP)my_refit_options, &was_refit_options);
            hook(c, @selector(copyAccelerationStructure:toAccelerationStructure:), (IMP)my_copy_structure, &was_copy_structure);
            hook(c, @selector(copyAndCompactAccelerationStructure:toAccelerationStructure:), (IMP)my_compact, &was_compact);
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

// When entry `stamp - 1` was written, in seconds of the card's clock; 0 if the card did not
// write it for this commit (`began` to `ended`; of a commit without times, since a second
// before the last commit's end), -1 for no stamp.
static double written(uint32_t stamp, double began, double ended) {
    if (!stamp) return -1;
    uint32_t at = stamp - 1;
    NSData *d = [heaps[at / HEAP] resolveCounterRange:NSMakeRange(at % HEAP, 1)];
    if (d.length < sizeof(MTL4TimestampHeapEntry)) return 0;
    double t = (double)((const MTL4TimestampHeapEntry *)d.bytes)->timestamp * tick_ns / 1e9;
    if (began > 0 && ended >= began) return t >= began - 0.05 && t <= ended + 0.05 ? t : 0;
    return t >= latest_end - 1.0 ? t : 0;
}

static NSString *name_of(void *pipeline) {
    os_unfair_lock_lock(&lock);
    NSString *name = [names objectForKey:(__bridge id)pipeline];
    os_unfair_lock_unlock(&lock);
    return name ?: [NSString stringWithFormat:@"%p", pipeline];
}

// Whether an indirect dispatch's record asks for no group at all (as far as it can be read).
// The card writes no timestamp behind such a dispatch, so it says nothing either way.
static BOOL empty(const Op *o) {
    if (o->kind != 2) return NO;
    if (o->logged) {
        const uint32_t *had = (const uint32_t *)((const char *)records.contents + (o->logged - 1) * 16);
        return had[0] == 0 || had[1] == 0 || had[2] == 0;
    }
    uint32_t now[3];
    if (record_at(o->address, now) == 1) return now[0] == 0 || now[1] == 0 || now[2] == 0;
    return o->readable == 1 && (o->seen[0] == 0 || o->seen[1] == 0 || o->seen[2] == 0);
}

static void failed(NSData *trail, NSError *error, double began, double ended) {
    NSString *why = error.description;
    BOOL hang = [why containsString:@"ErrorHang"], fault = [why containsString:@"ErrorPageFault"];
    if (!hang && !fault) return;
    long n = __sync_add_and_fetch(&failures, 1);
    if (n > (each ? 80 : 12)) return;
    const Op *ops = trail.bytes;
    int count = (int)(trail.length / sizeof(Op));
    // With `each`: the first piece of work that did not say it was done, and how many said so
    // after it (none, if the timestamps mean what they seem to). Times from the first stamp
    // written: a faulted commit has no times of its own.
    int first = -1, stamped = 0, done_before = 0, done_after = 0, unanswered = 0;
    double zero = 0;
    for (int i = 0; each && i < count; i++) {
        const Op *o = &ops[i];
        if (o->kind != 1 && o->kind != 2 && o->kind != 7) continue;
        if (!o->stamp || empty(o)) continue;
        stamped++;
        double t = written(o->stamp, began, ended);
        if (t > 0 && (zero == 0 || t < zero)) zero = t;
        if (first < 0 && t == 0) first = i;
        if (t > 0) *(first < 0 ? &done_before : &done_after) += 1;
        else unanswered++;
    }
    if (began > 0) zero = began;
    for (int i = 0; i < count && zero == 0; i++) {
        double t = written(ops[i].stamp, began, ended);
        if (t > 0) zero = t;
    }
    NSMutableString *text = [NSMutableString stringWithFormat:@"metal-trail: failure %ld, a commit ended with a %s after %.0f ms on the card; its %d records in order:\n", n, hang ? "hang" : "page fault", (ended - began) * 1e3, count];
    if (each) {
        [text appendFormat:@"metal-trail:   of its %d pieces of work with a timestamp %d were done, then %d were not, and %d behind the first of those were\n", stamped, done_before, unanswered, done_after];
        if (first >= 0) {
            const Op *o = &ops[first];
            if (o->kind == 7) [text appendFormat:@"metal-trail:   FIRST NOT DONE (failure %ld, %s): a structure %s\n", n, hang ? "hang" : "page fault", o->groups[0] == 1 ? "refit" : o->groups[0] == 2 ? "copy" : "build"];
            else [text appendFormat:@"metal-trail:   FIRST NOT DONE (failure %ld, %s): %@, %u threads a group\n", n, hang ? "hang" : "page fault", name_of(o->pipeline), o->threads];
        } else {
            [text appendFormat:@"metal-trail:   NONE NOT DONE (failure %ld, %s)\n", n, hang ? "hang" : "page fault"];
        }
        [text appendFormat:@"metal-trail:   the commit's time on the card %.6f to %.6f s; the last commit before ended at %.6f s\n", began, ended, latest_end];
    }
    // The whole trail if it is short; of a long one with `each`, what lies around the first not done.
    int from = 0, to = count;
    if (each && count > 700) {
        from = first < 0 ? count - 40 : (first > 40 ? first - 40 : 0);
        to = first < 0 ? count : (first + 40 < count ? first + 40 : count);
    }
    int renders = 0;
    for (int i = from; i < to; i++) {
        const Op *o = &ops[i];
        if (o->kind == 6) { renders++; continue; }
        if (renders) { [text appendFormat:@"metal-trail:   (%d render passes)\n", renders]; renders = 0; }
        double t = written(o->stamp, began, ended);
        NSString *when = t > 0 ? [NSString stringWithFormat:@"; done at %.0f us", (t - zero) * 1e6] : (t == 0 ? (empty(o) ? @"; (empty)" : @"; NOT DONE") : @"");
        switch (o->kind) {
        case 1:
            [text appendFormat:@"metal-trail:   dispatch  %@ %4u threads a group, %ux%ux%u groups%@\n", name_of(o->pipeline), o->threads, o->groups[0], o->groups[1], o->groups[2], when];
            break;
        case 2: {
            uint32_t now[3] = {0, 0, 0};
            int readable = record_at(o->address, now);
            [text appendFormat:@"metal-trail:   INDIRECT  %@ %4u threads a group, record at %#llx: ", name_of(o->pipeline), o->threads, o->address];
            if (o->readable == 1) [text appendFormat:@"when encoded %u x %u x %u; ", o->seen[0], o->seen[1], o->seen[2]];
            else [text appendFormat:@"when encoded %s; ", o->readable ? "not readable" : "in no buffer known"];
            if (readable == 1) [text appendFormat:@"now %u x %u x %u", now[0], now[1], now[2]];
            else [text appendString:@"now not readable"];
            if (o->logged) {
                const uint32_t *had = (const uint32_t *)((const char *)records.contents + (o->logged - 1) * 16);
                [text appendFormat:@"; ON THE CARD %u x %u x %u", had[0], had[1], had[2]];
            }
            [text appendFormat:@"%@\n", when];
            break;
        }
        case 3: [text appendFormat:@"metal-trail:   copy      %u bytes to %#llx\n", o->groups[0], o->address]; break;
        case 4:
            [text appendFormat:@"metal-trail:   barrier   %s: after %x before %x", o->groups[2] ? "queue" : "encoder", o->groups[0], o->groups[1]];
            if (t > 0) [text appendFormat:@"; the work before it was done at %.0f us\n", (t - zero) * 1e6];
            else if (t == 0) [text appendString:@"; THE WORK BEFORE IT WAS NOT DONE\n"];
            else [text appendString:@"\n"];
            break;
        case 5:
            if (t > 0) [text appendFormat:@"metal-trail:   -- compute encoder, made at %.0f us\n", (t - zero) * 1e6];
            else [text appendFormat:@"metal-trail:   -- compute encoder%s\n", t == 0 ? ", its timestamp not written" : ""];
            break;
        case 7:
            [text appendFormat:@"metal-trail:   STRUCTURE %s of %#llx, %u bytes%@\n", o->groups[0] == 1 ? "refit" : o->groups[0] == 2 ? "copy" : "build", o->address, o->groups[1], when];
            break;
        }
    }
    if (renders) [text appendFormat:@"metal-trail:   (%d render passes)\n", renders];
    fputs(text.UTF8String, stderr);
}

// A compute pipeline as it is made: its number, the asking thread's name, its Metal function.
static void made_one(id pipeline, NSString *function) {
    if (!pipeline) return;
    char thread[64] = "";
    pthread_getname_np(pthread_self(), thread, sizeof thread);
    long n = __sync_add_and_fetch(&made, 1);
    NSString *name = [NSString stringWithFormat:@"c%ld %s %@", n, thread, function ?: @"?"];
    os_unfair_lock_lock(&lock);
    [names setObject:name forKey:pipeline];
    os_unfair_lock_unlock(&lock);
    if (n <= 12 || n % 1000 == 0) fprintf(stderr, "metal-trail: pipeline %s\n", name.UTF8String);
}
static NSString *function_of(MTL4ComputePipelineDescriptor *d) {
    MTL4FunctionDescriptor *f = d.computeFunctionDescriptor;
    if ([f isKindOfClass:[MTL4LibraryFunctionDescriptor class]]) return ((MTL4LibraryFunctionDescriptor *)f).name;
    return NSStringFromClass([f class]);
}
static id my_c4(id compiler, SEL sel, MTL4ComputePipelineDescriptor *d, id task, NSError **error) {
    id p = ((id (*)(id, SEL, id, id, NSError **))was_c4)(compiler, sel, d, task, error);
    made_one(p, function_of(d));
    return p;
}
static id my_c4_linked(id compiler, SEL sel, MTL4ComputePipelineDescriptor *d, id linking, id task, NSError **error) {
    id p = ((id (*)(id, SEL, id, id, id, NSError **))was_c4_linked)(compiler, sel, d, linking, task, error);
    made_one(p, function_of(d));
    return p;
}
static id my_c3(id device, SEL sel, MTLComputePipelineDescriptor *d, NSUInteger options, id *reflection, NSError **error) {
    id p = ((id (*)(id, SEL, id, NSUInteger, id *, NSError **))was_c3)(device, sel, d, options, reflection, error);
    made_one(p, d.computeFunction.name);
    return p;
}
static id my_fn(id device, SEL sel, id<MTLFunction> function, NSError **error) {
    id p = ((id (*)(id, SEL, id, NSError **))was_fn)(device, sel, function, error);
    made_one(p, function.name);
    return p;
}

// With `each`: how long each pipeline's dispatches took in the commits that went well, a
// dispatch's time being from the timestamp before it in its commit to its own. Said every 20 s:
// the pipelines by their longest dispatch.
typedef struct { void *pipeline; long count; double sum, longest; } Took;
static Took *took;
static int took_count, took_room;
static double took_said;
static void went_well(NSData *trail, double began, double ended) {
    const Op *ops = trail.bytes;
    int count = (int)(trail.length / sizeof(Op));
    double before = began;
    os_unfair_lock_lock(&lock);
    for (int i = 0; i < count; i++) {
        const Op *o = &ops[i];
        if ((o->kind != 1 && o->kind != 2) || !o->stamp) continue;
        double t = written(o->stamp, began, ended);
        if (t <= 0) continue;
        double d = t - before;
        before = t;
        if (d < 0) continue;
        int at = -1;
        for (int k = 0; k < took_count && at < 0; k++) if (took[k].pipeline == o->pipeline) at = k;
        if (at < 0) {
            if (took_count == took_room) { took_room = took_room ? took_room * 2 : 1024; took = realloc(took, sizeof(Took) * took_room); }
            at = took_count++;
            took[at] = (Took){o->pipeline, 0, 0, 0};
        }
        took[at].count++;
        took[at].sum += d;
        if (d > took[at].longest) took[at].longest = d;
    }
    NSMutableString *text = nil;
    if (ended - took_said > 20) {
        took_said = ended;
        text = [NSMutableString stringWithFormat:@"metal-trail: the pipelines whose dispatches took longest in the commits that went well (%d pipelines):\n", took_count];
        // The twenty with the longest dispatch, and the twenty with the largest sum.
        for (int by = 0; by < 2; by++) {
            char *taken = calloc((size_t)took_count + 1, 1);
            [text appendFormat:@"metal-trail:   by %s:\n", by ? "the sum of their dispatches" : "their longest dispatch"];
            for (int n = 0; n < 20; n++) {
                int best = -1;
                for (int k = 0; k < took_count; k++) {
                    if (taken[k]) continue;
                    if (best < 0 || (by ? took[k].sum > took[best].sum : took[k].longest > took[best].longest)) best = k;
                }
                if (best < 0) break;
                taken[best] = 1;
                NSString *name = [names objectForKey:(__bridge id)took[best].pipeline];
                [text appendFormat:@"metal-trail:     longest %8.0f us, mean %7.0f us, %7ld dispatches, sum %8.1f ms: %@\n", took[best].longest * 1e6, took[best].sum / took[best].count * 1e6, took[best].count, took[best].sum * 1e3, name ?: @"?"];
            }
            free(taken);
        }
    }
    os_unfair_lock_unlock(&lock);
    if (text) fputs(text.UTF8String, stderr);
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
            if (!feedback.error && first && each) went_well(first, feedback.GPUStartTime, feedback.GPUEndTime);
            if (feedback.GPUEndTime > latest_end) latest_end = feedback.GPUEndTime;
        }];
    }
    @synchronized(pending) {
        [pending addObject:trail];
    }
    return options;
}
// Metal 4 runs a commit only over what a residency set of its queue or its buffers holds: the
// buffer the records are copied to is in one of this tool's, given to every queue seen.
static id<MTLResidencySet> residents;
static char resident_key;
static void resident(id queue) {
    if (!residents || objc_getAssociatedObject(queue, &resident_key)) return;
    objc_setAssociatedObject(queue, &resident_key, @YES, OBJC_ASSOCIATION_RETAIN);
    [(id<MTL4CommandQueue>)queue addResidencySet:residents];
}
static void my_commit(id queue, SEL sel, const id<MTL4CommandBuffer> *buffers, NSUInteger count) {
    resident(queue);
    MTL4CommitOptions *options = committing(buffers, count, nil);
    if (was_commit_options) {
        ((void (*)(id, SEL, const id<MTL4CommandBuffer> *, NSUInteger, id))was_commit_options)(queue, @selector(commit:count:options:), buffers, count, options);
    } else {
        ((void (*)(id, SEL, const id<MTL4CommandBuffer> *, NSUInteger))was_commit)(queue, sel, buffers, count);
    }
}
static void my_commit_options(id queue, SEL sel, const id<MTL4CommandBuffer> *buffers, NSUInteger count, MTL4CommitOptions *options) {
    resident(queue);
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
    if (!on || !*on || !strcmp(on, "0")) return;
    each = !strcmp(on, "each");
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
        if (each) {
            records = [device newBufferWithLength:RECORDS * 16 options:MTLResourceStorageModeShared];
            NSError *error = nil;
            residents = [device newResidencySetWithDescriptor:[MTLResidencySetDescriptor new] error:&error];
            if (residents && records) {
                [residents addAllocation:records];
                [residents commit];
            } else {
                fprintf(stderr, "metal-trail: no buffer for the records, or no residency set for it (%s): they are not copied\n", error.localizedDescription.UTF8String ?: "");
                records = nil;
            }
        }
        names = [NSMapTable mapTableWithKeyOptions:NSPointerFunctionsOpaqueMemory | NSPointerFunctionsOpaquePersonality valueOptions:NSPointerFunctionsStrongMemory];
        Class dc = object_getClass(device);
        hook(dc, @selector(newComputePipelineStateWithDescriptor:options:reflection:error:), (IMP)my_c3, &was_c3);
        hook(dc, @selector(newComputePipelineStateWithFunction:error:), (IMP)my_fn, &was_fn);
        id<MTL4Compiler> compiler = [device newCompilerWithDescriptor:[MTL4CompilerDescriptor new] error:NULL];
        if (compiler) {
            Class cc = object_getClass(compiler);
            hook(cc, @selector(newComputePipelineStateWithDescriptor:compilerTaskOptions:error:), (IMP)my_c4, &was_c4);
            hook(cc, @selector(newComputePipelineStateWithDescriptor:dynamicLinkingDescriptor:compilerTaskOptions:error:), (IMP)my_c4_linked, &was_c4_linked);
        }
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
        fprintf(stderr, "metal-trail: on (%s, %s, %s)%s\n", class_getName(dc), class_getName(qc), class_getName(bc), each ? "; a barrier and a timestamp behind every dispatch" : "");
    }
    return NULL;
}
