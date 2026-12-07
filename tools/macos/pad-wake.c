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
// `pad-wake --watch [<pid>]` stays, for as long as the process `<pid>` lives
// (for good without one), and does the same with every such pad that comes
// onto the bus meanwhile: this pad is back in its Xbox mode each time it is
// plugged in, and without that a title already running never gets it. It
// looks once a second, and begins with a pad only when it has seen it on
// the bus for a few seconds: begun with in the first second after it was
// plugged in, this pad took the configuration and the packet, said nothing,
// and then answered no later packet either until it was plugged in again
// (2026-12-07), while every time it had lain on the bus for some seconds
// first it moved. A pad that stays in its Xbox mode is sent the packet
// twice more, seconds apart, and then left alone for as long as it stays on
// the bus; so is one that could not be opened or claimed a few times.
//
// Built against libusb where the Mac has it (`brew install libusb`).

#include <libusb.h>
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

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

// Begins the protocol with one pad; whether the power-on packet went out.
static int wake(libusb_device *device, int configuration, unsigned char out, unsigned char in) {
    libusb_device_handle *h;
    if (libusb_open(device, &h)) return 0;
    int sent = 0, done = 0, now = -1;
    if (!libusb_get_configuration(h, &now) && now == 0) libusb_set_configuration(h, configuration);
    if (!libusb_claim_interface(h, 0)) {
        if (!libusb_interrupt_transfer(h, out, POWER_ON, sizeof POWER_ON, &sent, 500)) {
            done = 1;
            // What it says first is read, as a host would: the pad
            // leaves the bus while this waits if it changes its mode.
            unsigned char report[64];
            int got = 0;
            if (in) for (int k = 0; k < 2 && !libusb_interrupt_transfer(h, in, report, sizeof report, &got, 400); k++) {}
        }
        libusb_release_interface(h, 0);
    }
    libusb_close(h);
    return done;
}

// A pad of the protocol met on the bus while watching: where, what, at how
// many looks it was there, how often it was tried without the packet going
// out, how often the packet went out and at which look last.
struct met {
    unsigned char bus, address;
    unsigned short vendor, product;
    int looks, tries, sent, last, here;
};
// How many pads are followed, the looks a pad lies on the bus before it is
// begun with, the tries and packets one gets, and the looks between packets.
enum { MET = 16, SETTLE = 3, TRIES = 5, SENDS = 3, APART = 4 };

// One look at the bus. `met`: the pads of earlier looks when watching;
// none when the tool looks once, and then every pad is begun with at once.
static void look(libusb_context *ctx, struct met *met, const char *said) {
    libusb_device **list;
    ssize_t n = libusb_get_device_list(ctx, &list);
    for (int m = 0; met && m < MET; m++) met[m].here = 0;
    for (ssize_t i = 0; i < n; i++) {
        struct libusb_device_descriptor d;
        int configuration;
        unsigned char out, in;
        if (libusb_get_device_descriptor(list[i], &d) || !endpoints(list[i], &configuration, &out, &in)) continue;
        struct met *known = NULL;
        if (met) {
            unsigned char bus = libusb_get_bus_number(list[i]), address = libusb_get_device_address(list[i]);
            struct met *free = NULL;
            for (int m = 0; m < MET; m++) {
                if (met[m].looks && met[m].vendor == d.idVendor && met[m].product == d.idProduct &&
                    met[m].bus == bus && met[m].address == address) known = &met[m];
                else if (!free && !met[m].looks) free = &met[m];
            }
            if (!known && free) {
                known = free;
                *known = (struct met){bus, address, d.idVendor, d.idProduct, 0, 0, 0, 0, 0};
            }
            // (More pads than are followed: the rest is left alone.)
            if (!known) continue;
            known->here = 1;
            known->looks++;
            if (known->looks <= SETTLE || known->tries >= TRIES || known->sent >= SENDS) continue;
            if (known->sent && known->looks - known->last < APART) continue;
        }
        if (wake(list[i], configuration, out, in)) {
            // Said once for a pad, however often the packet goes out.
            if (!known || !known->sent) {
                printf(said, d.idVendor, d.idProduct);
                fflush(stdout);
            }
            if (known) {
                known->sent++;
                known->last = known->looks;
            }
        } else if (known) {
            known->tries++;
        }
    }
    for (int m = 0; met && m < MET; m++) {
        // A pad that left the bus (as one does that changes its mode) is
        // new when it comes again.
        if (!met[m].here) met[m] = (struct met){0};
        // One that is still there some looks after its last packet stays.
        if (met[m].sent == SENDS && met[m].looks - met[m].last == APART) {
            printf("pads: %04x:%04x stays in its Xbox mode; plugged in again it is begun with anew\n", met[m].vendor, met[m].product);
            fflush(stdout);
        }
    }
    if (n >= 0) libusb_free_device_list(list, 1);
}

int main(int argc, char **argv) {
    libusb_context *ctx;
    if (libusb_init(&ctx)) return 1;
    if (argc > 1 && !strcmp(argv[1], "--watch")) {
        pid_t watched = argc > 2 ? (pid_t)atol(argv[2]) : 0;
        struct met met[MET] = {{0}};
        // (Gone: no such process. One of another user's would be EPERM.)
        while (!watched || !kill(watched, 0) || errno != ESRCH) {
            look(ctx, met, "pads: began the Xbox protocol with %04x:%04x, plugged in while the title runs\n");
            sleep(1);
        }
    } else {
        look(ctx, NULL, "woken %04x:%04x\n");
    }
    libusb_exit(ctx);
    return 0;
}
