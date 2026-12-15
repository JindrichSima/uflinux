// Small, version-independent interface to the distribution's ICU. Formatters
// are owned by one thread and explicitly closed when that thread exits.
#include <unicode/udat.h>
#include <unicode/unum.h>
#include <unicode/ustring.h>
#include <stdint.h>

void *uf_format_open(const char *id, int kind, int wall) {
    UErrorCode err = U_ZERO_ERROR;
    if (kind >= 3) {
        UNumberFormat *number = unum_open(UNUM_DECIMAL, NULL, 0, id, NULL, &err);
        if (U_FAILURE(err)) return NULL;
        unum_setAttribute(number, UNUM_MIN_FRACTION_DIGITS, kind - 3);
        unum_setAttribute(number, UNUM_MAX_FRACTION_DIGITS, kind - 3);
        return number;
    }
    const UChar utc[] = { 85, 84, 67, 0 };
    UDateFormat *date = udat_open(kind == 0 ? UDAT_SHORT : UDAT_NONE,
        kind == 0 ? UDAT_NONE : kind == 1 ? UDAT_SHORT : UDAT_FULL,
        id, wall ? utc : NULL, wall ? 3 : 0, NULL, 0, &err);
    return U_SUCCESS(err) ? date : NULL;
}

void uf_format_close(void *fmt, int kind) {
    if (kind >= 3) unum_close(fmt);
    else udat_close(fmt);
}

int uf_format(void *fmt, int kind, double value, char *out, int capacity) {
    UErrorCode err = U_ZERO_ERROR;
    UChar buf[256];
    int n = kind >= 3 ? unum_formatDouble(fmt, value, buf, 256, NULL, &err)
                      : udat_format(fmt, value * 1000., buf, 256, NULL, &err);
    int len = 0;
    u_strToUTF8(out, capacity, &len, buf, n, &err);
    return U_SUCCESS(err) ? len : 0;
}
