#include <unicode/uloc.h>
#include <unicode/unorm2.h>
#include <unicode/uchar.h>
#include <unicode/ustring.h>
#include <xkbcommon/xkbcommon.h>
#include <stdlib.h>

const char *uf_locale(int i) {
    return i >= 0 && i < uloc_countAvailable() ? uloc_getAvailable(i) : NULL;
}
int uf_name(const char *id, const char *display, char *out, int cap) {
    UErrorCode err = U_ZERO_ERROR;
    UChar name[256];
    int n = uloc_getDisplayName(id, display, name, 256, &err);
    int len = 0;
    u_strToUTF8(out, cap, &len, name, n, &err);
    return U_SUCCESS(err) ? len : 0;
}

// Case fold and remove combining accents for accent-insensitive lookup.
int uf_fold(const char *s, char *out, int cap) {
    UErrorCode err = U_ZERO_ERROR;
    UChar input[1024], buf[2048];
    u_strFromUTF8(input, 1024, NULL, s, -1, &err);
    if (err != U_ZERO_ERROR) return 0;
    int n = unorm2_normalize(unorm2_getNFKDInstance(&err), input, -1, buf, 2048, &err);
    if (U_FAILURE(err)) return 0;
    int dst = 0;
    for (int i = 0; i < n; ++i)
        if (u_charType(buf[i]) != U_NON_SPACING_MARK) buf[dst++] = buf[i];
    int len = 0;
    u_strToUTF8(out, cap, &len, buf, dst, &err);
    return U_SUCCESS(err) ? len : 0;
}

struct xkb_state *uf_keyboard(const char *layout, const char *variant) {
    struct xkb_context *ctx = xkb_context_new(XKB_CONTEXT_NO_ENVIRONMENT_NAMES);
    if (!ctx) return NULL;
    struct xkb_rule_names rules = { .layout = layout, .variant = variant };
    struct xkb_keymap *map = xkb_keymap_new_from_names(ctx, &rules, 0);
    xkb_context_unref(ctx);
    if (!map) return NULL;
    struct xkb_state *state = xkb_state_new(map);
    xkb_keymap_unref(map);
    return state;
}
int uf_key(struct xkb_state *state, unsigned code, int pressed, char *out, int cap) {
    int len = pressed ? xkb_state_key_get_utf8(state, code, out, cap) : 0;
    xkb_state_update_key(state, code, pressed ? XKB_KEY_DOWN : XKB_KEY_UP);
    return len > 0 && len < cap ? len : 0;
}
