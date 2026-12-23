// SPDX-License-Identifier: GPL-3.0-only
#pragma once

// A sealed buffer cannot shrink beneath an in-progress texture upload.
// The connector is resolved against the trusted shell surface, never a path.
static gboolean wallpaper_request(UfPlugin *self, GVariant *params,
                                  GDBusMethodInvocation *call, gboolean clear)
{
    const char *output, *id;
    int width, height, handle;
    if (clear) g_variant_get(params, "(&s&s)", &output, &id);
    else g_variant_get(params, "(&s&siih)", &output, &id, &width, &height, &handle);
    if (strlen(id) != 32 || strlen(output) > 256) return FALSE;
    MetaDisplay *display = meta_plugin_get_display(META_PLUGIN(self));
    g_autoptr(GList) windows = meta_display_list_all_windows(display);
    for (GList *l = windows; l; l = l->next) {
        MetaWindow *window = l->data;
        if (g_strcmp0(output, g_object_get_data(G_OBJECT(window), "uf-output"))) continue;
        ClutterActor *shell = CLUTTER_ACTOR(meta_window_get_compositor_private(window));
        if (!shell) return FALSE;
        if (clear) {
            if (g_strcmp0(id, g_object_get_data(G_OBJECT(shell), "uf-wallpaper")) == 0) {
                clutter_actor_set_content(shell, NULL);
                g_object_set_data(G_OBJECT(shell), "uf-wallpaper", NULL);
            }
            return TRUE;
        }
        MtkRectangle bounds;
        meta_window_get_frame_rect(window, &bounds);
        if (width <= 0 || width > 4096 || height <= 0 || height > 4096 ||
            width != bounds.width || height != bounds.height) return FALSE;
        GUnixFDList *list = g_dbus_message_get_unix_fd_list(g_dbus_method_invocation_get_message(call));
        if (!list || handle < 0 || handle >= g_unix_fd_list_get_length(list)) return FALSE;
        g_autofd int fd = g_unix_fd_list_get(list, handle, NULL);
        int seals = fcntl(fd, F_GET_SEALS);
        int required = F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_WRITE;
        struct stat st;
        size_t size = (size_t)width * height * 4;
        if (seals < 0 || (seals & required) != required || fstat(fd, &st) ||
            !S_ISREG(st.st_mode) || st.st_size != size) return FALSE;
        void *bytes = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
        if (bytes == MAP_FAILED) return FALSE;
        ClutterBackend *backend = clutter_context_get_backend(clutter_actor_get_context(shell));
        CoglTexture *texture = COGL_TEXTURE(cogl_texture_2d_new_from_data(
            clutter_backend_get_cogl_context(backend), width, height,
            COGL_PIXEL_FORMAT_BGRA_8888_PRE, width * 4, bytes, NULL));
        munmap(bytes, size);
        if (!texture) return FALSE;
        g_autoptr(ClutterContent) content = clutter_texture_content_new_from_texture(texture, NULL);
        g_object_unref(texture);
        clutter_actor_set_content(shell, content);
        g_object_set_data_full(G_OBJECT(shell), "uf-wallpaper", g_strdup(id), g_free);
        return TRUE;
    }
    return FALSE;
}
