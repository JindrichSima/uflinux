/* Only used for a change by the verified D-Bus sender, never an admin reset.
 * The helper runs as root, so explicitly authenticate before pam_chauthtok. */
#include <security/pam_appl.h>
#include <stdlib.h>
#include <string.h>

struct credentials {
    const char *login, *password;
};

static int respond(int count, const struct pam_message **messages,
                   struct pam_response **out, void *data) {
    const struct credentials *input = data;
    if (count < 1 || count > PAM_MAX_NUM_MSG) return PAM_CONV_ERR;
    struct pam_response *responses = calloc(count, sizeof(*responses));
    if (!responses) return PAM_BUF_ERR;
    for (int i = 0; i < count; ++i) {
        const char *value = NULL;
        switch (messages[i]->msg_style) {
        case PAM_PROMPT_ECHO_OFF: value = input->password; break;
        case PAM_PROMPT_ECHO_ON: value = input->login; break;
        case PAM_ERROR_MSG: case PAM_TEXT_INFO: continue;
        }
        if (!value || !(responses[i].resp = strdup(value))) {
            for (int j = 0; j < i; ++j) {
                char *s = responses[j].resp;
                if (s) { explicit_bzero(s, strlen(s)); free(s); }
            }
            free(responses);
            return PAM_CONV_ERR;
        }
    }
    *out = responses;
    return PAM_SUCCESS;
}

int uflinux_change_password(const char *user, const char *current, const char *next) {
    struct credentials input = {user, current};
    struct pam_conv conv = {respond, &input};
    pam_handle_t *pam = NULL;
    if (pam_start("uflinux-settings", user, &conv, &pam) != PAM_SUCCESS) return 0;
    int status = pam_authenticate(pam, PAM_DISALLOW_NULL_AUTHTOK);
    if (status == PAM_SUCCESS) status = pam_acct_mgmt(pam, 0);
    const void *login = NULL;
    if ((status == PAM_SUCCESS || status == PAM_NEW_AUTHTOK_REQD) &&
        pam_get_item(pam, PAM_USER, &login) == PAM_SUCCESS && login && !strcmp(user, login)) {
        input.password = next;
        status = pam_chauthtok(pam, 0);
    } else {
        status = PAM_AUTH_ERR;
    }
    pam_end(pam, status);
    return status == PAM_SUCCESS;
}

// Check account expiry as well as password lock status before removing an admin.
int uflinux_account_available(const char *user) {
    struct credentials input = {user, NULL};
    struct pam_conv conv = {respond, &input};
    pam_handle_t *pam = NULL;
    if (pam_start("uflinux-settings", user, &conv, &pam) != PAM_SUCCESS) return 0;
    int status = pam_acct_mgmt(pam, 0);
    pam_end(pam, status);
    return status == PAM_SUCCESS;
}
