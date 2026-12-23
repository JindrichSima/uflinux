// SPDX-License-Identifier: GPL-3.0-only
#pragma once

// Keep the grabs scoped to the current desktop portal owner. A restart
// revokes every outstanding registration before a new owner is accepted.
static void portal_lost(GDBusConnection *bus, const char *name, gpointer data)
{
    UfPlugin *self = data;
    g_clear_pointer(&self->portal_owner, g_free);
    if (!self->portal_keys) return;
    MetaDisplay *display = meta_plugin_get_display(META_PLUGIN(self));
    GHashTableIter iter;
    gpointer key;
    g_hash_table_iter_init(&iter, self->portal_keys);
    while (g_hash_table_iter_next(&iter, &key, NULL))
        meta_display_ungrab_accelerator(display, GPOINTER_TO_UINT(key));
    g_clear_pointer(&self->portal_keys, g_hash_table_unref);
}

static void portal_ready(GDBusConnection *bus, const char *name, const char *owner, gpointer data)
{
    UfPlugin *self = data;
    portal_lost(bus, name, data);
    self->portal_owner = g_strdup(owner);
    self->portal_keys = g_hash_table_new(g_direct_hash, g_direct_equal);
}

static void portal_bind(UfPlugin *self, const char *sender, GVariant *params,
                        GDBusMethodInvocation *call, gboolean release)
{
    if (!self->portal_owner || g_strcmp0(self->portal_owner, sender) || (!release && locked())) {
        g_dbus_method_invocation_return_error_literal(call, G_IO_ERROR, G_IO_ERROR_PERMISSION_DENIED,
                                                      "Desktop portal unavailable");
        return;
    }
    MetaDisplay *display = meta_plugin_get_display(META_PLUGIN(self));
    guint action = 0;
    if (release) {
        g_variant_get(params, "(u)", &action);
        if (g_hash_table_remove(self->portal_keys, GUINT_TO_POINTER(action)))
            meta_display_ungrab_accelerator(display, action);
        g_dbus_method_invocation_return_value(call, NULL);
        return;
    }
    const char *key;
    g_variant_get(params, "(&s)", &key);
    if (key[0] == '<' && strlen(key) <= 80 && g_hash_table_size(self->portal_keys) < 128)
        action = meta_display_grab_accelerator(display, key,
            META_KEY_BINDING_IGNORE_AUTOREPEAT | META_KEY_BINDING_TRIGGER_RELEASE);
    if (action) g_hash_table_add(self->portal_keys, GUINT_TO_POINTER(action));
    g_dbus_method_invocation_return_value(call, g_variant_new("(u)", action));
}

static void portal_event(UfPlugin *self, guint action, guint time, gboolean pressed)
{
    if (locked() || !self->portal_keys ||
        !g_hash_table_contains(self->portal_keys, GUINT_TO_POINTER(action))) return;
    g_dbus_connection_emit_signal(self->bus, self->portal_owner, PATH, BUS, "Shortcut",
                                 g_variant_new("(ubt)", action, pressed, (guint64)time), NULL);
}

static void shortcut_released(MetaDisplay *display, guint action, ClutterInputDevice *device,
                              guint time, UfPlugin *self)
{
    for (guint i = 0; action && i < G_N_ELEMENTS(bindings); i++) {
        if (bindings[i].action != action || !g_str_has_suffix(bindings[i].key, "Mute")) continue;
        if (!locked() || media_key(&bindings[i]))
            g_spawn_command_line_async(bindings[i].command, NULL);
        return;
    }
    portal_event(self, action, time, FALSE);
}
