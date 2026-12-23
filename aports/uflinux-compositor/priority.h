// SPDX-License-Identifier: GPL-3.0-only
#pragma once
#include <glib.h>
#include <glib/gstdio.h>
#include <fcntl.h>
#include <unistd.h>

#define CGROOT "/sys/fs/cgroup"

typedef struct {
    char *session;
    char *boosted;
    gboolean fullscreen;
    guint timer;
} UfPriority;

static char *uf_group(pid_t pid)
{
    g_autofree char *file = g_strdup_printf("/proc/%d/cgroup", pid);
    g_autofree char *lines = NULL;
    if (!g_file_get_contents(file, &lines, NULL, NULL)) return NULL;
    g_auto(GStrv) groups = g_strsplit(lines, "\n", -1);
    for (int i = 0; groups[i]; i++)
        if (g_str_has_prefix(groups[i], "0::/uflinux-"))
            return g_strdup(groups[i] + 3);
    return NULL;
}

static gboolean uf_put(const char *path, const char *key, const char *value)
{
    g_autofree char *file = g_build_filename(CGROOT, path, key, NULL);
    int fd = open(file, O_CLOEXEC | O_WRONLY | O_NOFOLLOW);
    if (fd < 0) return FALSE;
    gboolean ok = write(fd, value, strlen(value)) == (ssize_t)strlen(value);
    close(fd);
    return ok;
}

static void uf_weight(const char *group, gboolean focus, gboolean fullscreen)
{
    if (!group) return;
    uf_put(group, "cpu.weight", focus ? "400" : "100");
    g_autofree char *capacity = NULL;
    if (!g_file_get_contents(CGROOT "/dmem.capacity", &capacity, NULL, NULL)) return;
    g_auto(GStrv) regions = g_strsplit(capacity, "\n", -1);
    for (int i = 0; regions[i]; i++) {
        char *sep = strchr(regions[i], ' ');
        if (!sep || !g_str_has_prefix(regions[i], "drm/") || !strstr(regions[i], "/vram")) continue;
        *sep++ = 0;
        guint64 bytes = g_ascii_strtoull(sep, NULL, 10);
        g_autofree char *value = g_strdup_printf("%s %" G_GUINT64_FORMAT, regions[i],
            focus && fullscreen ? bytes / 10 * 9 : 0);
        uf_put(group, "dmem.low", value);
    }
}

static void uf_init_priority(UfPriority *p)
{
    g_autofree char *group = uf_group(getpid());
    if (!group || !g_str_has_suffix(group, "/base")) return;
    p->session = g_path_get_dirname(group);
}

// The kernel enforces delegation at the common ancestor. Never use a client
// supplied PID to move anything outside this login's base group.
static char *uf_application(UfPriority *p, pid_t pid)
{
    if (!p->session || pid <= 1 || pid == getpid()) return NULL;
    g_autofree char *group = uf_group(pid);
    if (!group) return NULL;
    g_autofree char *prefix = g_strconcat(p->session, "/apps/app-", NULL);
    if (g_str_has_prefix(group, prefix) && !strchr(group + strlen(prefix), '/'))
        return g_strdup(group);
    g_autofree char *base = g_strconcat(p->session, "/base", NULL);
    if (!g_str_equal(group, base)) return NULL;
    g_autofree char *id = g_strdup_printf("%d", pid);
    g_autofree char *app = g_strconcat(prefix, id, NULL);
    g_autofree char *path = g_strconcat(CGROOT, app, NULL);
    if (g_mkdir(path, 0755) < 0) return NULL;
    if (!uf_put(app, "cgroup.procs", id)) {
        g_rmdir(path);
        return NULL;
    }
    return g_steal_pointer(&app);
}

static void uf_prune(UfPriority *p)
{
    if (!p->session) return;
    g_autofree char *path = g_build_filename(CGROOT, p->session, "apps", NULL);
    g_autoptr(GDir) dir = g_dir_open(path, 0, NULL);
    if (!dir) return;
    const char *name;
    while ((name = g_dir_read_name(dir))) {
        if (!g_str_has_prefix(name, "app-")) continue;
        g_autofree char *child = g_build_filename(path, name, NULL);
        g_rmdir(child); // cgroupfs refuses removal of populated groups.
    }
}

static void uf_clear_priority(UfPriority *p)
{
    g_clear_handle_id(&p->timer, g_source_remove);
    uf_weight(p->boosted, FALSE, FALSE);
    g_clear_pointer(&p->boosted, g_free);
    uf_prune(p);
    g_clear_pointer(&p->session, g_free);
}
