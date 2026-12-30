#include <gtk/gtk.h>
#include <gtk/gtkx.h>
#include <webkit2/webkit2.h>
#include <signal.h>
#include <sys/prctl.h>
static gboolean navigate(WebKitWebView *view, WebKitPolicyDecision *decision, WebKitPolicyDecisionType kind, gpointer base){
    (void)view;
    if(kind==WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION){webkit_policy_decision_ignore(decision);return TRUE;}
    if(kind==WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION){
        WebKitNavigationAction *action=webkit_navigation_policy_decision_get_navigation_action(WEBKIT_NAVIGATION_POLICY_DECISION(decision));
        const char *uri=webkit_uri_request_get_uri(webkit_navigation_action_get_request(action));
        if(!g_str_has_prefix(uri,base)){webkit_policy_decision_ignore(decision);return TRUE;}
    }
    return FALSE;
}
void ipfs_linux_view(unsigned long parent,const char *url) {
    prctl(PR_SET_PDEATHSIG,SIGTERM);
    if(parent)gdk_set_allowed_backends("x11");
    gtk_init(NULL,NULL);
    GtkWidget *window=parent?gtk_plug_new(parent):gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_title(GTK_WINDOW(window),"IPFS Desktop · Artwork");
    gtk_window_set_default_size(GTK_WINDOW(window),680,680);
    WebKitWebContext *context=webkit_web_context_new_ephemeral();
    webkit_web_context_set_sandbox_enabled(context,TRUE);
    WebKitWebView *web=WEBKIT_WEB_VIEW(webkit_web_view_new_with_context(context));
    WebKitSettings *prefs=webkit_web_view_get_settings(web);
    webkit_settings_set_javascript_can_open_windows_automatically(prefs,FALSE);
    webkit_settings_set_media_playback_requires_user_gesture(prefs,TRUE);
    webkit_settings_set_enable_webrtc(prefs,FALSE);
    char *prefix=g_strndup(url,strrchr(url,'/')-url+1);
    g_signal_connect(web,"decide-policy",G_CALLBACK(navigate),prefix);
    g_signal_connect(window,"destroy",G_CALLBACK(gtk_main_quit),NULL);
    gtk_container_add(GTK_CONTAINER(window),GTK_WIDGET(web));
    gtk_widget_show_all(window);
    webkit_web_view_load_uri(web,url);
    gtk_main();
    g_free(prefix);
}
