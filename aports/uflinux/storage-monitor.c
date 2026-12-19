/* Only the polling loop stays resident. Python validates the mounted pair
 * before starting the monitor and revalidates it before any emergency resize. */
#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <syslog.h>
#include <unistd.h>

static void run(const char *program, const char *arg)
{
    pid_t pid = fork();
    if (pid < 0) { perror("fork"); return; }
    if (!pid) {
        execlp(program, program, arg, (char *)NULL);
        _exit(127);
    }
    int status;
    while (waitpid(pid, &status, 0) < 0) {
        if (errno != EINTR) return;
    }
    if (status && strcmp(program, "wall"))
        syslog(LOG_WARNING, "%s %s failed", program, arg);
}

static int sample(int last, int trim)
{
    FILE *pipe = popen("lvs --noheadings --units m --nosuffix -o lv_size,data_percent,metadata_percent -- \"$UFLINUX_POOL\"", "r");
    if (!pipe) return last;
    double size, data, meta;
    char extra;
    int count = fscanf(pipe, "%lf %lf %lf %c", &size, &data, &meta, &extra);
    if (pclose(pipe) || count != 3 || !(size >= 1 && size <= 33554432 &&
        data >= 0 && data <= 100 && meta >= 0 && meta <= 100)) {
        syslog(LOG_WARNING, "Cannot read thin pool usage");
        return last;
    }
    int total = (int)size, free_mb = (int)(total * (1 - data / 100)) - 1;
    const char *tmp = "/run/uflinux-pool.tmp";
    FILE *out = fopen(tmp, "w");
    if (out) {
        int ok = fprintf(out, "%d %d\n", total, free_mb > 0 ? free_mb : 0);
        if (fclose(out) || ok < 0 || rename(tmp, "/run/uflinux-pool")) {
            syslog(LOG_WARNING, "Cannot publish thin pool usage");
            unlink(tmp);
        }
    } else {
        syslog(LOG_WARNING, "Cannot write thin pool usage");
    }
    double pressure = data > meta ? data : meta;
    int level = pressure >= 95 ? 95 : pressure >= 90 ? 90 : pressure >= 80 ? 80 : 0;
    if (level && level != last) {
        char msg[128];
        snprintf(msg, sizeof msg, "UFlinux storage warning: pool data %.2f%%, metadata %.2f%%", data, meta);
        syslog(level >= 90 ? LOG_CRIT : LOG_WARNING, "%s", msg);
        run("wall", msg);
    }
    if (level == 95) run("/usr/libexec/uflinux-storage", "emergency");
    if (trim) { run("fstrim", "/"); run("fstrim", "/home"); }
    return level;
}

int main(int argc, char **argv)
{
    if (setenv("LC_ALL", "C", 1)) return 1;
    if (argc != 2 || !strchr(argv[1], '/') || setenv("UFLINUX_POOL", argv[1], 1)) return 1;
    openlog("uflinux-storage", LOG_PID, LOG_DAEMON);
    int last = -1;
    for (unsigned tick = 0;; tick = (tick + 1) % 8640) {
        last = sample(last, tick == 0);
        sleep(10);
    }
}
