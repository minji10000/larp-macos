// metal-accel: what D3DMetal does with acceleration structures on Metal: where each is made (heap,
// offset, size), built, refitted, copied and compacted, and whether structures alive at one time
// overlap in their heap. LARP_METAL_ACCEL=<file> has the report, rewritten every 3 s.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <crt_externs.h>
#import <objc/runtime.h>
#import <os/lock.h>
#import <pthread.h>

static const char *report_path;
static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
static NSMutableDictionary<NSString *, NSNumber *> *counts;
static NSMutableArray<NSString *> *notes;
static char info_key;

@interface AInfo : NSObject {
  @public
    void *heap;
    unsigned long long offset, size;
    int placed;
}
@end
@implementation AInfo
@end

// The placed structures alive, by heap.
static NSMapTable<id, AInfo *> *alive; // weak structure -> info

static void add(NSString *k) {
    os_unfair_lock_lock(&lock);
    counts[k] = @(counts[k].longLongValue + 1);
    os_unfair_lock_unlock(&lock);
}
static void note(NSString *text) {
    os_unfair_lock_lock(&lock);
    if (notes.count < 60) [notes addObject:text];
    os_unfair_lock_unlock(&lock);
}

static IMP was_dev_size, was_dev_desc, was_heap_size, was_heap_desc, was_heap_size_at, was_heap_desc_at, was_new_heap, was_compute,
    was_build, was_refit_a, was_refit_b, was_copy, was_compact, was_write_size;

static void hook(Class c, SEL sel, IMP ours, IMP *was) {
    Method m = class_getInstanceMethod(c, sel);
    if (!m) return;
    *was = method_getImplementation(m);
    IMP replaced = class_replaceMethod(c, sel, ours, method_getTypeEncoding(m));
    if (replaced) *was = replaced;
}

static void made(id structure, void *heap, unsigned long long offset, int placed, NSString *how) {
    if (!structure) { add([NSString stringWithFormat:@"MADE %@: failed", how]); return; }
    AInfo *info = [AInfo new];
    info->heap = heap;
    info->offset = offset;
    info->size = [(id<MTLAccelerationStructure>)structure size];
    info->placed = placed;
    objc_setAssociatedObject(structure, &info_key, info, OBJC_ASSOCIATION_RETAIN);
    add([NSString stringWithFormat:@"MADE %@", how]);
    if (!placed) return;
    os_unfair_lock_lock(&lock);
    // Does it lie over a structure still alive in the same heap?
    int over = 0, same = 0;
    unsigned long long other_at = 0, other_size = 0;
    for (id key in alive) {
        AInfo *o = [alive objectForKey:key];
        if (o && o->heap == heap && offset < o->offset + o->size && o->offset < offset + info->size) {
            if (o->offset == offset && o->size == info->size) { same++; continue; }
            over++;
            other_at = o->offset;
            other_size = o->size;
        }
    }
    [alive setObject:info forKey:structure];
    os_unfair_lock_unlock(&lock);
    if (same) add(@"AGAIN a placed structure made where one of the same size is still alive");
    if (over) {
        add(@"OVERLAP a placed structure made over part of another still alive in its heap");
        note([NSString stringWithFormat:@"overlap: new %llu bytes at %#llx over %d alive, one of %llu bytes at %#llx (heap %p)", info->size, offset, over, other_size, other_at, heap]);
    }
}

static id my_dev_size(id device, SEL sel, NSUInteger size) {
    id s = ((id (*)(id, SEL, NSUInteger))was_dev_size)(device, sel, size);
    made(s, NULL, 0, 0, @"by the device, by size");
    return s;
}
static id my_dev_desc(id device, SEL sel, id d) {
    id s = ((id (*)(id, SEL, id))was_dev_desc)(device, sel, d);
    made(s, NULL, 0, 0, @"by the device, by descriptor");
    return s;
}
static id my_heap_size(id heap, SEL sel, NSUInteger size) {
    id s = ((id (*)(id, SEL, NSUInteger))was_heap_size)(heap, sel, size);
    made(s, (__bridge void *)heap, 0, 0, @"in a heap, where the heap puts it");
    return s;
}
static id my_heap_desc(id heap, SEL sel, id d) {
    id s = ((id (*)(id, SEL, id))was_heap_desc)(heap, sel, d);
    made(s, (__bridge void *)heap, 0, 0, @"in a heap by descriptor, where the heap puts it");
    return s;
}
static id my_heap_size_at(id heap, SEL sel, NSUInteger size, NSUInteger offset) {
    id s = ((id (*)(id, SEL, NSUInteger, NSUInteger))was_heap_size_at)(heap, sel, size, offset);
    made(s, (__bridge void *)heap, offset, 1, @"in a heap at an offset, by size");
    return s;
}
static id my_heap_desc_at(id heap, SEL sel, id d, NSUInteger offset) {
    id s = ((id (*)(id, SEL, id, NSUInteger))was_heap_desc_at)(heap, sel, d, offset);
    made(s, (__bridge void *)heap, offset, 1, @"in a heap at an offset, by descriptor");
    return s;
}
static id my_new_heap(id device, SEL sel, id descriptor) {
    id heap = ((id (*)(id, SEL, id))was_new_heap)(device, sel, descriptor);
    if (heap) {
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            Class c = object_getClass(heap);
            hook(c, @selector(newAccelerationStructureWithSize:), (IMP)my_heap_size, &was_heap_size);
            hook(c, @selector(newAccelerationStructureWithDescriptor:), (IMP)my_heap_desc, &was_heap_desc);
            hook(c, @selector(newAccelerationStructureWithSize:offset:), (IMP)my_heap_size_at, &was_heap_size_at);
            hook(c, @selector(newAccelerationStructureWithDescriptor:offset:), (IMP)my_heap_desc_at, &was_heap_desc_at);
        });
    }
    return heap;
}

static NSString *kind(id d) {
    if ([d isKindOfClass:[MTLPrimitiveAccelerationStructureDescriptor class]]) return @"bottom level";
    if ([d isKindOfClass:[MTLInstanceAccelerationStructureDescriptor class]]) return @"top level (instances by index)";
    if ([d isKindOfClass:[MTLIndirectInstanceAccelerationStructureDescriptor class]]) return @"top level (indirect instances)";
    return NSStringFromClass([d class]);
}
static void my_build(id encoder, SEL sel, id structure, id d, MTL4BufferRange scratch) {
    AInfo *info = objc_getAssociatedObject(structure, &info_key);
    add([NSString stringWithFormat:@"BUILD %@ into a structure %@", kind(d), info ? (info->placed ? @"placed at an offset" : @"not placed") : @"made before the tracer"]);
    if ([d isKindOfClass:[MTLPrimitiveAccelerationStructureDescriptor class]] && info) {
        MTLAccelerationStructureSizes need = [[(id<MTLAccelerationStructure>)structure device] accelerationStructureSizesWithDescriptor:d];
        if (need.accelerationStructureSize > info->size) {
            add(@"TOO SMALL a bottom level built into a structure smaller than Metal asks for its inputs");
            note([NSString stringWithFormat:@"too small: a build needing %lu bytes into a structure of %llu", (unsigned long)need.accelerationStructureSize, info->size]);
        }
    }
    ((void (*)(id, SEL, id, id, MTL4BufferRange))was_build)(encoder, sel, structure, d, scratch);
}
static void my_refit_a(id encoder, SEL sel, id source, id d, id dest, MTL4BufferRange scratch) {
    add([NSString stringWithFormat:@"REFIT %@%@", kind(d), dest == nil || dest == source ? @" in place" : @" into another"]);
    ((void (*)(id, SEL, id, id, id, MTL4BufferRange))was_refit_a)(encoder, sel, source, d, dest, scratch);
}
static void my_refit_b(id encoder, SEL sel, id source, id d, id dest, MTL4BufferRange scratch, NSUInteger options) {
    add([NSString stringWithFormat:@"REFIT %@%@ (options %lu)", kind(d), dest == nil || dest == source ? @" in place" : @" into another", (unsigned long)options]);
    ((void (*)(id, SEL, id, id, id, MTL4BufferRange, NSUInteger))was_refit_b)(encoder, sel, source, d, dest, scratch, options);
}
static void my_copy(id encoder, SEL sel, id source, id dest) {
    AInfo *a = objc_getAssociatedObject(source, &info_key), *b = objc_getAssociatedObject(dest, &info_key);
    add([NSString stringWithFormat:@"COPY a structure%@", a && b && b->size < a->size ? @" INTO A SMALLER ONE" : @""]);
    ((void (*)(id, SEL, id, id))was_copy)(encoder, sel, source, dest);
}
static void my_compact(id encoder, SEL sel, id source, id dest) {
    AInfo *a = objc_getAssociatedObject(source, &info_key), *b = objc_getAssociatedObject(dest, &info_key);
    NSString *sizes = !a || !b ? @"" : b->size >= a->size ? @" into one as large as the source" : @" into a smaller one";
    add([NSString stringWithFormat:@"COMPACT a structure%@", sizes]);
    ((void (*)(id, SEL, id, id))was_compact)(encoder, sel, source, dest);
}
static void my_write_size(id encoder, SEL sel, id structure, MTLGPUAddress buffer) {
    add(@"SIZE the compacted size of a structure written to a buffer");
    ((void (*)(id, SEL, id, MTLGPUAddress))was_write_size)(encoder, sel, structure, buffer);
}

static id my_compute(id cb, SEL sel) {
    id encoder = ((id (*)(id, SEL))was_compute)(cb, sel);
    if (encoder) {
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            Class c = object_getClass(encoder);
            hook(c, @selector(buildAccelerationStructure:descriptor:scratchBuffer:), (IMP)my_build, &was_build);
            hook(c, @selector(refitAccelerationStructure:descriptor:destination:scratchBuffer:), (IMP)my_refit_a, &was_refit_a);
            hook(c, @selector(refitAccelerationStructure:descriptor:destination:scratchBuffer:options:), (IMP)my_refit_b, &was_refit_b);
            hook(c, @selector(copyAccelerationStructure:toAccelerationStructure:), (IMP)my_copy, &was_copy);
            hook(c, @selector(copyAndCompactAccelerationStructure:toAccelerationStructure:), (IMP)my_compact, &was_compact);
            hook(c, @selector(writeCompactedAccelerationStructureSize:toBuffer:), (IMP)my_write_size, &was_write_size);
        });
    }
    return encoder;
}

static void *begin(void *unused) {
    (void)unused;
    sleep(1);
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        counts = [NSMutableDictionary new];
        notes = [NSMutableArray new];
        alive = [NSMapTable weakToStrongObjectsMapTable];
        Class dc = object_getClass(device);
        hook(dc, @selector(newAccelerationStructureWithSize:), (IMP)my_dev_size, &was_dev_size);
        hook(dc, @selector(newAccelerationStructureWithDescriptor:), (IMP)my_dev_desc, &was_dev_desc);
        hook(dc, @selector(newHeapWithDescriptor:), (IMP)my_new_heap, &was_new_heap);
        id<MTL4CommandBuffer> cb = [device newCommandBuffer];
        hook(object_getClass(cb), @selector(computeCommandEncoder), (IMP)my_compute, &was_compute);
        fprintf(stderr, "metal-accel: on; the report goes to %s\n", report_path);
    }
    for (;;) {
        sleep(3);
        @autoreleasepool {
            os_unfair_lock_lock(&lock);
            NSDictionary *now = [counts copy];
            NSArray *said = [notes copy];
            NSUInteger live = alive.count;
            os_unfair_lock_unlock(&lock);
            NSMutableString *text = [NSMutableString stringWithFormat:@"placed structures alive: %lu\n", (unsigned long)live];
            for (NSString *k in [now.allKeys sortedArrayUsingSelector:@selector(compare:)]) [text appendFormat:@"%9lld  %@\n", [now[k] longLongValue], k];
            for (NSString *n in said) [text appendFormat:@"  %@\n", n];
            [text writeToFile:[NSString stringWithUTF8String:report_path] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        }
    }
    return NULL;
}

__attribute__((constructor)) static void start(void) {
    report_path = getenv("LARP_METAL_ACCEL");
    if (!report_path || !*report_path) return;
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
