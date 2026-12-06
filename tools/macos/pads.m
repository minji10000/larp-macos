// Which game pads the Mac has, and whether Apple's GameController framework
// shows them: what `larp.sh` decides Wine's pad backend by (docs/macos.md,
// "Game pads").
//
// Wine's HID bus leaves game pads to SDL. SDL on a Mac takes a pad from the
// GameController framework when that framework says it supports the pad's
// HID device, and otherwise from IOHID itself. For some pads the framework
// says it does and then shows no controller: a GameSir G7 Pro in its USB
// gamepad mode (3537:1022) on macOS 27.2 is one, and neither SDL nor Wine's
// XInput then sees a pad at all. With SDL_JOYSTICK_MFI=0 SDL takes such a
// pad from IOHID, and with a mapping of its buttons (`pads.txt`) Wine shows
// it to XInput.
//
// Prints a line for each HID game pad or joystick,
//   pad <vendor>:<product> <transport> <identifier> <name>
// (the identifier is the one SDL knows the pad by, for a mapping), and then
// how many controllers the framework shows after a moment,
//   gamecontroller <count>
// Nothing at all when the Mac has no such HID device.
//
//   clang -fobjc-arc -O2 -framework IOKit -framework GameController -framework Foundation -o larp-pads pads.m
#import <Foundation/Foundation.h>
#import <GameController/GameController.h>
#import <IOKit/hid/IOHIDManager.h>

static long number(IOHIDDeviceRef device, CFStringRef key) {
    long value = 0;
    CFTypeRef property = IOHIDDeviceGetProperty(device, key);
    if (property && CFGetTypeID(property) == CFNumberGetTypeID()) {
        CFNumberGetValue(property, kCFNumberLongType, &value);
    }
    return value;
}

static NSString *text(IOHIDDeviceRef device, CFStringRef key) {
    CFTypeRef property = IOHIDDeviceGetProperty(device, key);
    return property && CFGetTypeID(property) == CFStringGetTypeID() ? (__bridge NSString *)property : @"?";
}

int main(void) {
    @autoreleasepool {
        IOHIDManagerRef manager = IOHIDManagerCreate(kCFAllocatorDefault, kIOHIDOptionsTypeNone);
        // Generic desktop: joystick (4), game pad (5), multi-axis controller (8).
        NSMutableArray *matching = [NSMutableArray array];
        for (NSNumber *usage in @[@4, @5, @8]) {
            [matching addObject:@{@kIOHIDDeviceUsagePageKey: @1, @kIOHIDDeviceUsageKey: usage}];
        }
        IOHIDManagerSetDeviceMatchingMultiple(manager, (__bridge CFArrayRef)matching);
        IOHIDManagerOpen(manager, kIOHIDOptionsTypeNone);
        NSSet *devices = CFBridgingRelease(IOHIDManagerCopyDevices(manager));
        if (devices.count == 0) {
            return 0;
        }
        for (id each in devices) {
            IOHIDDeviceRef device = (__bridge IOHIDDeviceRef)each;
            long vendor = number(device, CFSTR(kIOHIDVendorIDKey)), product = number(device, CFSTR(kIOHIDProductIDKey));
            long version = number(device, CFSTR(kIOHIDVersionNumberKey));
            NSString *transport = text(device, CFSTR(kIOHIDTransportKey));
            // SDL's identifier: the bus (3 USB, 5 Bluetooth), then vendor,
            // product and version, each 16 bits with the low byte first.
            int bus = [transport caseInsensitiveCompare:@"Bluetooth"] == NSOrderedSame ? 5 : 3;
            printf("pad %04lx:%04lx %s %02x000000%02lx%02lx0000%02lx%02lx0000%02lx%02lx0000 %s\n", vendor, product,
                   transport.UTF8String, bus, vendor & 0xff, vendor >> 8 & 0xff, product & 0xff, product >> 8 & 0xff,
                   version & 0xff, version >> 8 & 0xff, text(device, CFSTR(kIOHIDProductKey)).UTF8String);
        }
        // The framework finds its controllers on the run loop, a moment
        // after it is first asked.
        [GCController controllers];
        [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:1.5]];
        printf("gamecontroller %lu\n", (unsigned long)[GCController controllers].count);
    }
    return 0;
}
