// SPDX-License-Identifier: GPL-3.0-only
#pragma once
#include "meta/meta-idle-monitor.h"
#include "ext-idle-notify-v1-server-protocol.h"

typedef struct {
    MetaIdleMonitor *monitor;
    struct wl_resource *resource;
    guint idle, resume;
} IdleTimer;

static void resumed(MetaIdleMonitor *monitor, guint watch, gpointer data)
{
    IdleTimer *timer = data;
    timer->resume = 0;
    ext_idle_notification_v1_send_resumed(timer->resource);
}

static void idled(MetaIdleMonitor *monitor, guint watch, gpointer data)
{
    IdleTimer *timer = data;
    if (timer->resume) return;
    timer->resume = meta_idle_monitor_add_user_active_watch(monitor, resumed, timer, NULL);
    ext_idle_notification_v1_send_idled(timer->resource);
}

static void idle_free(struct wl_resource *resource)
{
    IdleTimer *timer = wl_resource_get_user_data(resource);
    if (timer->idle) meta_idle_monitor_remove_watch(timer->monitor, timer->idle);
    if (timer->resume) meta_idle_monitor_remove_watch(timer->monitor, timer->resume);
    g_object_unref(timer->monitor);
    g_free(timer);
}

static void idle_destroy(struct wl_client *client, struct wl_resource *resource)
{
    wl_resource_destroy(resource);
}

static void idle_watch(struct wl_client *client, struct wl_resource *manager, uint32_t id,
                       uint32_t timeout, struct wl_resource *seat)
{
    static const struct ext_idle_notification_v1_interface iface = { .destroy = idle_destroy };
    struct wl_resource *resource = wl_resource_create(client, &ext_idle_notification_v1_interface, 1, id);
    if (!resource) { wl_client_post_no_memory(client); return; }
    IdleTimer *timer = g_new0(IdleTimer, 1);
    timer->resource = resource;
    timer->monitor = g_object_ref(meta_backend_get_core_idle_monitor(wl_resource_get_user_data(manager)));
    wl_resource_set_implementation(resource, &iface, timer, idle_free);
    timer->idle = meta_idle_monitor_add_idle_watch_full(timer->monitor, MAX(timeout, 1u),
        idled, timer, NULL, META_IDLE_MONITOR_WATCH_FLAGS_START_NOW);
}

static void idle_bind(struct wl_client *client, void *data, uint32_t version, uint32_t id)
{
    static const struct ext_idle_notifier_v1_interface iface = {
        .destroy = idle_destroy, .get_idle_notification = idle_watch
    };
    struct wl_resource *resource = wl_resource_create(client, &ext_idle_notifier_v1_interface, 1, id);
    if (resource) wl_resource_set_implementation(resource, &iface, data, NULL);
    else wl_client_post_no_memory(client);
}
