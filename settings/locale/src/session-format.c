// Optional ABI for standalone desktop clients (Files and Store). Session
// preferences are applied at login, so each thread needs at most one handle
// per style. Avoid passing ICU or Rust types across package boundaries.
#include <glib.h>
#include "format.c"

typedef struct { void *slots[7]; } Formats;

static void destroy(gpointer p) {
    Formats *formats = p;
    for (int i = 0; i < 7; ++i)
        if (formats->slots[i]) uf_format_close(formats->slots[i], i);
    g_free(formats);
}

static GPrivate cache = G_PRIVATE_INIT(destroy);

// Styles 0,1,2 are time, short and full date. 3..6 are decimal precision 0..3.
// Zero signals the caller to use its original presentation.
int uf_session_format(int style, double value, char *out, int capacity) {
    if (style < 0 || style >= 7 || capacity <= 0) return 0;
    Formats *formats = g_private_get(&cache);
    if (!formats) {
        formats = g_new0(Formats, 1);
        g_private_set(&cache, formats);
    }
    void **slot = &formats->slots[style];
    if (!*slot) {
        const char *id = g_getenv("LC_ALL");
        if (!id || !*id) id = g_getenv("UFLINUX_REGIONAL_LOCALE");
        if (!id || !*id) id = g_getenv(style < 3 ? "LC_TIME" : "LC_NUMERIC");
        if (!id || !*id) id = g_getenv("LANG");
        if (!id || !*id || !strcmp(id,"POSIX") || !strcmp(id,"C") || g_str_has_prefix(id,"C.")) return 0;
        *slot = uf_format_open(id, style, 0);
    }
    return *slot ? uf_format(*slot, style, value, out, capacity) : 0;
}
