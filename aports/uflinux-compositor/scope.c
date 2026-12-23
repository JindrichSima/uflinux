// SPDX-License-Identifier: GPL-3.0-only
// Optional greetd session hook. Never authorize login or change an existing
// login manager's unified scope. The session boundary remains root-owned.
#define _GNU_SOURCE
#include <security/pam_modules.h>
#include <security/pam_ext.h>
#include <fcntl.h>
#include <dirent.h>
#include <pwd.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define ROOT "/sys/fs/cgroup"
struct scope {
    char dir[96];
    char original[256];
};

static int put(const char *dir, const char *file, const char *value)
{
    char path[512];
    snprintf(path, sizeof(path), "%s/%s", dir, file);
    int fd = open(path, O_WRONLY | O_CLOEXEC | O_NOFOLLOW);
    if (fd < 0) return 0;
    int ok = write(fd, value, strlen(value)) == (ssize_t)strlen(value);
    close(fd);
    return ok;
}

static void cleanup(pam_handle_t *pam, void *data, int status)
{
    struct scope *s = data;
    char path[128];
    put(s->original, "cgroup.procs", "0");
    snprintf(path, sizeof(path), "%s/base", s->dir);
    rmdir(path);
    snprintf(path, sizeof(path), "%s/apps", s->dir);
    DIR *apps = opendir(path);
    if (apps) {
        struct dirent *entry;
        while ((entry = readdir(apps)))
            if (!strncmp(entry->d_name, "app-", 4))
                unlinkat(dirfd(apps), entry->d_name, AT_REMOVEDIR);
        closedir(apps);
    }
    rmdir(path);
    rmdir(s->dir);
    free(s);
}

PAM_EXTERN int pam_sm_open_session(pam_handle_t *pam, int flags, int argc, const char **argv)
{
    const char *name = NULL;
    if (geteuid() || pam_get_user(pam, &name, NULL) != PAM_SUCCESS || !name)
        return PAM_IGNORE;
    struct passwd *pw = getpwnam(name);
    if (!pw || pw->pw_uid < 1000 || pw->pw_uid == 65534) return PAM_IGNORE;
    uid_t uid = pw->pw_uid;
    FILE *f = fopen("/proc/self/cgroup", "re");
    if (!f) return PAM_IGNORE;
    char line[256];
    struct scope *s = calloc(1, sizeof(*s));
    while (s && fgets(line, sizeof(line), f)) {
        if (!strcmp(line, "0::/\n") || !strcmp(line, "0::/openrc/greetd\n")) {
            line[strcspn(line, "\n")] = 0;
            snprintf(s->original, sizeof(s->original), ROOT "%s", line + 3);
            break;
        }
    }
    fclose(f);
    if (!s || !*s->original) { free(s); return PAM_IGNORE; }
    snprintf(s->dir, sizeof(s->dir), ROOT "/uflinux-%u-%d", uid, getpid());
    if (mkdir(s->dir, 0755)) { free(s); return PAM_IGNORE; }
    char base[128], apps[128], path[160];
    snprintf(base, sizeof(base), "%s/base", s->dir);
    snprintf(apps, sizeof(apps), "%s/apps", s->dir);
    put(ROOT, "cgroup.subtree_control", "+cpu");
    put(ROOT, "cgroup.subtree_control", "+dmem");
    put(s->dir, "cgroup.subtree_control", "+cpu");
    put(s->dir, "cgroup.subtree_control", "+dmem");
    if (mkdir(base, 0755) || mkdir(apps, 0755)) goto fail;
    put(apps, "cgroup.subtree_control", "+cpu");
    put(apps, "cgroup.subtree_control", "+dmem");
    put(apps, "cgroup.max.depth", "1");
    put(apps, "cgroup.max.descendants", "256");
    // Parent protection bounds the total available to all app groups.
    put(s->dir, "cpu.weight", "100");
    f = fopen(ROOT "/dmem.capacity", "re");
    if (f) {
        char key[128], value[160];
        unsigned long long bytes;
        while (fscanf(f, "%127s %llu", key, &bytes) == 2) {
            if (strncmp(key, "drm/", 4) || !strstr(key, "/vram")) continue;
            snprintf(value, sizeof(value), "%s %llu", key, bytes / 10 * 9);
            put(s->dir, "dmem.low", value);
            put(apps, "dmem.low", value);
        }
        fclose(f);
    }
    // Permit migration only between descendants of this login.
    const char *dirs[] = {s->dir, apps, base};
    for (unsigned i = 0; i < 3; i++) {
        snprintf(path, sizeof(path), "%s/cgroup.procs", dirs[i]);
        if (chown(path, uid, -1)) goto fail;
    }
    if (chown(apps, uid, -1) || !put(base, "cgroup.procs", "0")) goto fail;
    if (pam_set_data(pam, "uflinux-scope", s, cleanup) != PAM_SUCCESS) goto fail;
    return PAM_SUCCESS;
fail:
    cleanup(pam, s, 0);
    return PAM_IGNORE;
}

PAM_EXTERN int pam_sm_close_session(pam_handle_t *pam, int flags, int argc, const char **argv)
{
    return PAM_IGNORE;
}
