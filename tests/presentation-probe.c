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

enum { W = 640, H = 360, BYTES = W * H * 4 };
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

static void output(void *data, struct wp_presentation_feedback *f, struct wl_output *out) {}
static void presented(void *data, struct wp_presentation_feedback *f,
                      uint32_t shi, uint32_t slo, uint32_t ns, uint32_t refresh,
                      uint32_t hi, uint32_t lo, uint32_t flags) {
    uint64_t stamp = (((uint64_t)shi << 32) + slo) * 1000000000 + ns;
    printf("%" PRIu64 " %u %u\n", stamp, refresh, flags);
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
        phase = (phase + 4) % W;
        for (int y = 0; y < H; ++y)
            for (int x = 0; x < W; ++x)
                p->pixels[y * W + x] = ((x + phase) % W < 32) ? 0x79c4f2 : 0x1d303b;
        wl_surface_attach(surface, p->buffer, 0, 0);
        wl_surface_damage(surface, 0, 0, W, H);
        wl_callback_add_listener(wl_surface_frame(surface), &callback, NULL);
        wp_presentation_feedback_add_listener(wp_presentation_feedback(presentation, surface), &feedback, NULL);
        wl_surface_commit(surface);
        break;
    }
}
static void configure(void *data, struct xdg_surface *s, uint32_t serial) {
    xdg_surface_ack_configure(s, serial);
    if (!phase && !frames) { due = 1; draw(); }
}
static const struct xdg_surface_listener configured = {configure};
static void ping(void *data, struct xdg_wm_base *base, uint32_t serial) {
    xdg_wm_base_pong(base, serial);
}
static const struct xdg_wm_base_listener alive = {ping};
static void global(void *data, struct wl_registry *r, uint32_t id, const char *name, uint32_t version) {
#define BIND(target, protocol) if (!strcmp(name, #protocol)) target = wl_registry_bind(r, id, &protocol##_interface, 1)
    BIND(compositor, wl_compositor);
    BIND(shm, wl_shm);
    BIND(wm, xdg_wm_base);
    BIND(presentation, wp_presentation);
}
static void gone(void *data, struct wl_registry *r, uint32_t name) {}
static const struct wl_registry_listener registry = {global, gone};
int main(int argc, char **argv) {
    if (argc != 2 || !(limit = atoi(argv[1]))) return 1;
    struct wl_display *d = wl_display_connect(NULL);
    if (!d) return 1;
    wl_registry_add_listener(wl_display_get_registry(d), &registry, NULL);
    if (wl_display_roundtrip(d) < 0 || !compositor || !wm || !shm || !presentation) {
        fputs("Requires xdg-shell, wl_shm and wp_presentation\n", stderr);
        return 1;
    }
    xdg_wm_base_add_listener(wm, &alive, NULL);
    int fd = memfd_create("uflinux-pacing", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, 3 * BYTES)) return 1;
    uint32_t *pixels = mmap(NULL, 3 * BYTES, PROT_WRITE, MAP_SHARED, fd, 0);
    if (pixels == MAP_FAILED) return 1;
    struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, 3 * BYTES);
    for (int i = 0; i < 3; ++i) {
        slots[i].pixels = pixels + i * W * H;
        slots[i].buffer = wl_shm_pool_create_buffer(pool, i * BYTES, W, H, 4 * W, WL_SHM_FORMAT_XRGB8888);
        wl_buffer_add_listener(slots[i].buffer, &released, &slots[i]);
    }
    wl_shm_pool_destroy(pool);
    close(fd);
    surface = wl_compositor_create_surface(compositor);
    struct xdg_surface *s = xdg_wm_base_get_xdg_surface(wm, surface);
    xdg_surface_add_listener(s, &configured, NULL);
    struct xdg_toplevel *top = xdg_surface_get_toplevel(s);
    xdg_toplevel_set_title(top, "UFlinux presentation probe");
    wl_surface_commit(surface);
    while (frames < limit)
        if (wl_display_dispatch(d) < 0) return 1;
    wl_display_disconnect(d);
    return 0;
}
