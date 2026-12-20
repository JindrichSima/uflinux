// Unprivileged PAM client for the owner of the locked session.
#include <pwd.h>
#include <security/pam_appl.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

struct answer { const char *name, *password; };

static int converse(int count, const struct pam_message **messages,
                    struct pam_response **out, void *data) {
    struct answer *answer = data;
    if (count < 1 || count > PAM_MAX_NUM_MSG) return PAM_CONV_ERR;
    struct pam_response *replies = calloc(count, sizeof(*replies));
    if (!replies) return PAM_BUF_ERR;
    for (int i = 0; i < count; ++i) {
        const char *value;
        switch (messages[i]->msg_style) {
        case PAM_PROMPT_ECHO_OFF:
            value = answer->password;
            answer->password = NULL;
            break;
        case PAM_PROMPT_ECHO_ON: value = answer->name; break;
        case PAM_ERROR_MSG: case PAM_TEXT_INFO: continue;
        default: value = NULL;
        }
        if (!value || !(replies[i].resp = strdup(value))) {
            for (int j = 0; j < i; ++j) free(replies[j].resp);
            free(replies);
            return PAM_CONV_ERR;
        }
    }
    *out = replies;
    return PAM_SUCCESS;
}

int uflinux_unlock(const char *password) {
    struct passwd entry, *owner = NULL;
    char buffer[16384];
    if (getpwuid_r(getuid(), &entry, buffer, sizeof(buffer), &owner) || !owner)
        return 0;
    struct answer data = { owner->pw_name, password };
    struct pam_conv conv = { converse, &data };
    pam_handle_t *pam = NULL;
    if (pam_start("uflinux-lockscreen", data.name, &conv, &pam) != PAM_SUCCESS)
        return 0;
    int status = pam_authenticate(pam, PAM_DISALLOW_NULL_AUTHTOK);
    const void *name = NULL;
    int allowed = status == PAM_SUCCESS && pam_get_item(pam, PAM_USER, &name) == PAM_SUCCESS
        && name && strcmp(name, data.name) == 0;
    pam_end(pam, status);
    return allowed;
}
