// pad-wake: begins the Xbox protocol with USB game pads that speak only it,
// for `larp.sh` (docs/macos.md, "Game pads").
//
// A pad plugged in in its Xbox mode shows one vendor-specific interface
// (class ff/47/d0). macOS has no driver for that: the device is left without
// a configuration, there is no HID device, and neither Apple's
// GameController framework nor SDL, and so no XInput slot under Wine, has a
// pad. A GameSir G7 Pro (3537:109c) answers a host that begins the protocol
// by coming back as an ordinary HID gamepad (3537:1022), which SDL takes, and
// stays one until it is unplugged. This does what such a host does first:
// gives the device its configuration, claims the interface and sends the
// protocol's power-on packet, as the probe that first moved the pad did
// (2026-12-06, and again on 2026-12-07).
//
// Prints one line for each pad it began the protocol with, `woken
// <vendor>:<product>`, and nothing when there is none. A pad a driver
// already holds is left alone: its interface cannot be claimed.
//
// Built against libusb where the Mac has it (`brew install libusb`).

#include <libusb.h>
#include <stdio.h>

// The interface of the Xbox protocol on USB, and its first packet from the
// host: power on, to the whole device.
enum { CLASS = 0xff, SUBCLASS = 0x47, PROTOCOL = 0xd0 };
static unsigned char POWER_ON[] = {0x05, 0x20, 0x00, 0x01, 0x00};

// The interrupt endpoints of the device's first interface if that is the
// protocol's: out and in; 0 if it is another kind of device.
static int endpoints(libusb_device *device, int *configuration, unsigned char *out, unsigned char *in) {
    struct libusb_config_descriptor *c;
    if (libusb_get_config_descriptor(device, 0, &c)) return 0;
    int found = 0;
    *configuration = c->bConfigurationValue;
    *out = *in = 0;
    if (c->bNumInterfaces > 0 && c->interface[0].num_altsetting > 0) {
        const struct libusb_interface_descriptor *f = &c->interface[0].altsetting[0];
        if (f->bInterfaceNumber == 0 && f->bInterfaceClass == CLASS && f->bInterfaceSubClass == SUBCLASS &&
            f->bInterfaceProtocol == PROTOCOL) {
            for (int e = 0; e < f->bNumEndpoints; e++) {
                const struct libusb_endpoint_descriptor *p = &f->endpoint[e];
                if ((p->bmAttributes & 3) != LIBUSB_TRANSFER_TYPE_INTERRUPT) continue;
                if (p->bEndpointAddress & LIBUSB_ENDPOINT_IN) { if (!*in) *in = p->bEndpointAddress; }
                else if (!*out) *out = p->bEndpointAddress;
            }
            found = *out != 0;
        }
    }
    libusb_free_config_descriptor(c);
    return found;
}

int main(void) {
    libusb_context *ctx;
    if (libusb_init(&ctx)) return 1;
    libusb_device **list;
    ssize_t n = libusb_get_device_list(ctx, &list);
    for (ssize_t i = 0; i < n; i++) {
        struct libusb_device_descriptor d;
        int configuration;
        unsigned char out, in;
        if (libusb_get_device_descriptor(list[i], &d) || !endpoints(list[i], &configuration, &out, &in)) continue;
        libusb_device_handle *h;
        if (libusb_open(list[i], &h)) continue;
        int now = -1;
        if (!libusb_get_configuration(h, &now) && now == 0) libusb_set_configuration(h, configuration);
        if (!libusb_claim_interface(h, 0)) {
            int sent = 0;
            if (!libusb_interrupt_transfer(h, out, POWER_ON, sizeof POWER_ON, &sent, 500)) {
                printf("woken %04x:%04x\n", d.idVendor, d.idProduct);
                // What it says first is read, as a host would: the pad
                // leaves the bus while this waits if it changes its mode.
                unsigned char report[64];
                int got = 0;
                if (in) for (int k = 0; k < 2 && !libusb_interrupt_transfer(h, in, report, sizeof report, &got, 400); k++) {}
            }
            libusb_release_interface(h, 0);
        }
        libusb_close(h);
    }
    libusb_free_device_list(list, 1);
    libusb_exit(ctx);
    return 0;
}
