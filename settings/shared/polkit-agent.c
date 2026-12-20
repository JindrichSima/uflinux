/* Authentication is implemented by libpolkit-agent-1/PAM, not by the settings helper. */
#define POLKIT_AGENT_I_KNOW_API_IS_SUBJECT_TO_CHANGE
#include <polkitagent/polkitagent.h>
#include <unistd.h>
#include <pwd.h>

typedef void (*UfCallback)(int, const char *, const char *, int, void *);
typedef struct { PolkitAgentListener parent; GTask *task; PolkitAgentSession *session;
    GPtrArray *identities; GPtrArray *names; gchar *cookie;
    GCancellable *cancel; gulong cancel_id; gchar *message; UfCallback callback; void *data; gpointer registration; } UfAgent;
typedef struct { PolkitAgentListenerClass parent; } UfAgentClass;
G_DEFINE_TYPE(UfAgent, uf_agent, POLKIT_AGENT_TYPE_LISTENER)

static void finish(UfAgent *agent, gboolean canceled) {
    if (!agent->task) return;
    GTask *task=agent->task;agent->task=NULL;
    if (agent->cancel && agent->cancel_id) g_cancellable_disconnect(agent->cancel,agent->cancel_id);
    agent->cancel_id=0;g_clear_object(&agent->cancel);g_clear_object(&agent->session);
    g_clear_pointer(&agent->cookie, g_free);
    g_clear_pointer(&agent->identities, g_ptr_array_unref);
    g_clear_pointer(&agent->names, g_ptr_array_unref);
    agent->callback(2,"","",0,agent->data);
    if (canceled) g_task_return_new_error(task,POLKIT_ERROR,POLKIT_ERROR_CANCELLED,"Authentication canceled");
    else g_task_return_boolean(task,TRUE);
    g_object_unref(task);g_clear_pointer(&agent->message,g_free);
}
static void completed(PolkitAgentSession *session, gboolean gained, UfAgent *agent) {(void)session;(void)gained;finish(agent,FALSE);}
static void request(PolkitAgentSession *session,const gchar *prompt,gboolean echo,UfAgent *agent){(void)session;agent->callback(0,prompt,agent->message,echo,agent->data);}
static void information(PolkitAgentSession *session,const gchar *text,UfAgent *agent){(void)session;agent->callback(1,text,agent->message,0,agent->data);}
static void cancel_session(UfAgent *agent) {
    if (agent->session) {
        /* cancel() can emit completed synchronously. Finish with the explicit
         * cancellation result before any ordinary completion can win. */
        g_signal_handlers_disconnect_by_data(agent->session, agent);
        polkit_agent_session_cancel(agent->session);
    }
    finish(agent, TRUE);
}
static void canceled(GCancellable *cancel,UfAgent *agent){(void)cancel;
    /* Do not disconnect a cancellable from inside its own signal handler. */
    agent->cancel_id=0;cancel_session(agent);
}
/* Keep the exact identities polkit supplied. The UI can select only an index. */
static void select_identity(UfAgent *agent, guint index) {
    if (!agent->task || agent->session || index >= agent->identities->len) return;
    PolkitIdentity *identity = g_ptr_array_index(agent->identities, index);
    const gchar *login = g_ptr_array_index(agent->names, index);
    gchar *message = g_strdup_printf("%s\n\n%s", agent->message, login);
    g_free(agent->message);
    agent->message = message;
    agent->session = polkit_agent_session_new(identity, agent->cookie);
    g_signal_connect(agent->session,"request",G_CALLBACK(request),agent);
    g_signal_connect(agent->session,"show-info",G_CALLBACK(information),agent);
    g_signal_connect(agent->session,"show-error",G_CALLBACK(information),agent);
    g_signal_connect(agent->session,"completed",G_CALLBACK(completed),agent);
    polkit_agent_session_initiate(agent->session);
}

static void begin(PolkitAgentListener *listener,const gchar *action,const gchar *message,const gchar *icon,
    PolkitDetails *details,const gchar *cookie,GList *identities,GCancellable *cancel,GAsyncReadyCallback callback,gpointer data){
    (void)action;(void)icon;(void)details;UfAgent *agent=(UfAgent *)listener;
    if(agent->task){GTask *task=g_task_new(listener,cancel,callback,data);g_task_return_new_error(task,G_IO_ERROR,G_IO_ERROR_PENDING,"Another authentication is pending");g_object_unref(task);return;}
    if(!identities){GTask *task=g_task_new(listener,cancel,callback,data);g_task_return_new_error(task,G_IO_ERROR,G_IO_ERROR_FAILED,"No administrator identity available");g_object_unref(task);return;}
    agent->task=g_task_new(listener,cancel,callback,data);
    agent->message=g_strdup(message);
    agent->cookie=g_strdup(cookie);
    agent->identities=g_ptr_array_new_with_free_func(g_object_unref);
    agent->names=g_ptr_array_new_with_free_func(g_free);
    for (GList *i=identities; i; i=i->next) {
        if (!POLKIT_IS_UNIX_USER(i->data)) continue;
        uid_t uid=polkit_unix_user_get_uid(i->data);
        struct passwd record, *user=NULL;
        char buf[16384];
        if (getpwuid_r(uid,&record,buf,sizeof buf,&user) || !user) continue;
        gint pos=uid==getuid() ? 0 : -1;
        g_ptr_array_insert(agent->identities,pos,g_object_ref(i->data));
        g_ptr_array_insert(agent->names,pos,g_strdup(user->pw_name));
    }
    if (cancel) {
        agent->cancel=g_object_ref(cancel);
        agent->cancel_id=g_cancellable_connect(cancel,G_CALLBACK(canceled),agent,NULL);
    }
    if (!agent->task) return;
    if (!agent->names->len) { finish(agent,TRUE); return; }
    if (agent->names->len==1) { select_identity(agent,0); return; }
    g_ptr_array_add(agent->names,NULL);
    gchar *names=g_strjoinv("\n",(gchar **)agent->names->pdata);
    agent->callback(3,names,agent->message,0,agent->data);
    g_free(names);
}
static gboolean end(PolkitAgentListener *listener,GAsyncResult *result,GError **error){(void)listener;return g_task_propagate_boolean(G_TASK(result),error);}
static void uf_agent_class_init(UfAgentClass *klass){PolkitAgentListenerClass *listener=POLKIT_AGENT_LISTENER_CLASS(klass);listener->initiate_authentication=begin;listener->initiate_authentication_finish=end;}
static void uf_agent_init(UfAgent *agent){(void)agent;}

void *uf_polkit_register(UfCallback callback,void *data){
    GError *error=NULL;PolkitSubject *subject=polkit_unix_session_new_for_process_sync(getpid(),NULL,&error);
    if(!subject){g_clear_error(&error);return NULL;}
    UfAgent *agent=g_object_new(uf_agent_get_type(),NULL);agent->callback=callback;agent->data=data;
    agent->registration=polkit_agent_listener_register(POLKIT_AGENT_LISTENER(agent),POLKIT_AGENT_REGISTER_FLAGS_NONE,subject,NULL,NULL,&error);
    g_object_unref(subject);if(!agent->registration){g_clear_error(&error);g_object_unref(agent);return NULL;}return agent;
}
void uf_polkit_response(void *ptr,const char *response){
    UfAgent *agent=ptr;
    if (!agent || !agent->task) return;
    if (agent->session) polkit_agent_session_response(agent->session,response);
    else select_identity(agent,(guint)g_ascii_strtoull(response,NULL,10));
}
void uf_polkit_cancel(void *ptr){if(ptr)cancel_session(ptr);}
void uf_polkit_unregister(void *ptr){UfAgent *agent=ptr;if(!agent)return;uf_polkit_cancel(ptr);if(agent->registration)polkit_agent_listener_unregister(agent->registration);g_object_unref(agent);}
