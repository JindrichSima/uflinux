// One visible, continuously updating client. Only wp_presentation timestamps
// count. Frame callbacks schedule the next draw, never serve as measurements.
#define _GNU_SOURCE
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include "presentation-time.h"
#include "xdg-shell.h"

static int width = 640, height = 360, scrolling;
static struct wl_surface *overlay;
static struct wl_buffer *overlay_buffer;

struct slot {
    struct wl_buffer *buffer;
    uint32_t *pixels;
    int busy;
};
static struct slot slots[3];
static struct wl_compositor *compositor;
static struct wl_shm *shm;
static struct xdg_wm_base *wm;
static struct wp_presentation *presentation;
static struct wl_surface *surface;
static unsigned limit, frames, phase;
static int due;

// Output names are stable across sessions on a fixed monitor layout.
// The name event is sent once per wl_output. The probe owns it until exit.
static void named(void *data, struct wl_output *out, const char *name) {
    wl_output_set_user_data(out, strdup(name));
}
static void geometry(void *d, struct wl_output *o, int32_t x, int32_t y, int32_t w, int32_t h,
                     int32_t subpixel, const char *make, const char *model, int32_t transform) {}
static void mode(void *d, struct wl_output *o, uint32_t flags, int32_t w, int32_t h, int32_t refresh) {}
static void done(void *d, struct wl_output *o) {}
static void scale(void *d, struct wl_output *o, int32_t factor) {}
static void description(void *d, struct wl_output *o, const char *desc) {}
static const struct wl_output_listener monitor = {geometry, mode, done, scale, named, description};
static void output(void *data, struct wp_presentation_feedback *f, struct wl_output *out) {
    const char *name = wl_output_get_user_data(out);
    wp_presentation_feedback_set_user_data(f, data ? (void *)"multiple" : (void *)name);
}
static void presented(void *data, struct wp_presentation_feedback *f,
                      uint32_t shi, uint32_t slo, uint32_t ns, uint32_t refresh,
                      uint32_t hi, uint32_t lo, uint32_t flags) {
    uint64_t stamp = (((uint64_t)shi << 32) + slo) * 1000000000 + ns;
    printf("%" PRIu64 " %u %u %s\n", stamp, refresh, flags, data ? (char *)data : "-");
    ++frames;
    wp_presentation_feedback_destroy(f);
}
static void discarded(void *data, struct wp_presentation_feedback *f) {
    puts("discarded");
    wp_presentation_feedback_destroy(f);
}
static const struct wp_presentation_feedback_listener feedback = {output, presented, discarded};

static void draw(void);
static void next(void *data, struct wl_callback *cb, uint32_t time) {
    wl_callback_destroy(cb);
    due = 1;
    draw();
}
static const struct wl_callback_listener callback = {next};
static void release(void *data, struct wl_buffer *buffer) {
    ((struct slot *)data)->busy = 0;
    draw();
}
static const struct wl_buffer_listener released = {release};
static void draw(void) {
    if (!due || frames >= limit) return;
    for (struct slot *p = slots; p < slots + 3; p++) {
        if (p->busy) continue;
        due = 0;
        p->busy = 1;
        phase = (phase + 4) % (scrolling ? height : width);
        for (int y = 0; y < height; ++y)
            for (int x = 0; x < width; ++x)
                p->pixels[y * width + x] = scrolling
                    ? (((y + phase) % 36 < 16 && x > 48 && x < width - 80) ? 0x26374a : 0xe6edf3)
                    : (((x + phase) % width < 32) ? 0x79c4f2 : 0x1d303b);
        wl_surface_attach(surface, p->buffer, 0, 0);
        wl_surface_damage(surface, 0, 0, width, height);
        wl_callback_add_listener(wl_surface_frame(surface), &callback, NULL);
        wp_presentation_feedback_add_listener(wp_presentation_feedback(presentation, surface), &feedback, NULL);
        wl_surface_commit(surface);
        break;
    }
}
static void configure(void *data, struct xdg_surface *s, uint32_t serial) {
    xdg_surface_ack_configure(s, serial);
    if (data) {
        wl_surface_attach(overlay, overlay_buffer, 0, 0);
        wl_surface_damage(overlay, 0, 0, 320, 180);
        wl_surface_commit(overlay);
    } else if (!frames && !phase) {
        due = 1;
        draw();
    }
}
static const struct xdg_surface_listener configured = {configure};
static void ping(void *data, struct xdg_wm_base *base, uint32_t serial) {
    xdg_wm_base_pong(base, serial);
}
static const struct xdg_wm_base_listener alive = {ping};
static void global(void *data, struct wl_registry *r, uint32_t id, const char *name, uint32_t version) {
#define BIND(target, protocol) if (!strcmp(name, #protocol)) target = wl_registry_bind(r, id, &protocol##_interface, 1)
    if (!strcmp(name, "wl_output") && version >= 4) {
        struct wl_output *out = wl_registry_bind(r, id, &wl_output_interface, 4);
        wl_output_add_listener(out, &monitor, NULL);
    }
    BIND(compositor, wl_compositor);
    BIND(shm, wl_shm);
    BIND(wm, xdg_wm_base);
    BIND(presentation, wp_presentation);
}
static void gone(void *data, struct wl_registry *r, uint32_t name) {}
static const struct wl_registry_listener registry = {global, gone};
int main(int argc, char **argv) {
    if ((argc != 2 && argc != 3) || !(limit = atoi(argv[1]))) return 1;
    int overlap = argc == 3 && !strcmp(argv[2], "overlap");
    scrolling = argc == 3 && !strcmp(argv[2], "scroll");
    if (overlap || scrolling) { width = 960; height = 540; }
    int bytes = width * height * 4;
    int total = 3 * bytes + (overlap ? 320 * 180 * 4 : 0);
    struct wl_display *d = wl_display_connect(NULL);
    if (!d) return 1;
    wl_registry_add_listener(wl_display_get_registry(d), &registry, NULL);
    if (wl_display_roundtrip(d) < 0 || !compositor || !wm || !shm || !presentation) {
        fputs("Requires xdg-shell, wl_shm and wp_presentation\n", stderr);
        return 1;
    }
    xdg_wm_base_add_listener(wm, &alive, NULL);
    int fd = memfd_create("uflinux-pacing", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, total)) return 1;
    uint32_t *pixels = mmap(NULL, total, PROT_WRITE, MAP_SHARED, fd, 0);
    if (pixels == MAP_FAILED) return 1;
    struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, total);
    for (int i = 0; i < 3; ++i) {
        slots[i].pixels = pixels + i * width * height;
        slots[i].buffer = wl_shm_pool_create_buffer(pool, i * bytes, width, height, 4 * width, WL_SHM_FORMAT_XRGB8888);
        wl_buffer_add_listener(slots[i].buffer, &released, &slots[i]);
    }
    if (overlap) {
        int overlay_offset = 3 * bytes;
        overlay_buffer = wl_shm_pool_create_buffer(pool, overlay_offset, 320, 180, 320 * 4,
                                                    WL_SHM_FORMAT_XRGB8888);
        memset((char *)pixels + overlay_offset, 0x80, 320 * 180 * 4);
    }
    wl_shm_pool_destroy(pool);
    close(fd);
    surface = wl_compositor_create_surface(compositor);
    struct xdg_surface *s = xdg_wm_base_get_xdg_surface(wm, surface);
    xdg_surface_add_listener(s, &configured, NULL);
    struct xdg_toplevel *top = xdg_surface_get_toplevel(s);
    xdg_toplevel_set_title(top, "UFlinux presentation probe");
    wl_surface_commit(surface);
    if (overlap) {
        while (!frames) if (wl_display_dispatch(d) < 0) return 1;
        overlay = wl_compositor_create_surface(compositor);
        struct xdg_surface *child = xdg_wm_base_get_xdg_surface(wm, overlay);
        xdg_surface_add_listener(child, &configured, overlay);
        struct xdg_toplevel *other = xdg_surface_get_toplevel(child);
        xdg_toplevel_set_parent(other, top);
        xdg_toplevel_set_title(other, "UFlinux overlap");
        wl_surface_commit(overlay);
    }
    while (frames < limit)
        if (wl_display_dispatch(d) < 0) return 1;
    wl_display_disconnect(d);
    return 0;
}
