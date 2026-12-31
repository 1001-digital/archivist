#include <gtk/gtk.h>
#include <glib-unix.h>
#include <stdio.h>
#include <string.h>

// GTK's stock Open response navigates into directories and rejects mixed
// selections. A custom response returns the selected rows as they are.
enum { CHOOSE = 1 };

static void selection_changed(GtkFileChooser *chooser, gpointer data) {
    char *path = gtk_file_chooser_get_filename(chooser);
    gtk_dialog_set_response_sensitive(GTK_DIALOG(data), CHOOSE, path != NULL);
    g_free(path);
}

static gboolean parent_closed(gint fd, GIOCondition condition, gpointer dialog) {
    (void)fd;
    (void)condition;
    gtk_dialog_response(GTK_DIALOG(dialog), GTK_RESPONSE_CANCEL);
    return G_SOURCE_REMOVE;
}

int archivist_pick_local(void) {
    if (!gtk_init_check(NULL, NULL)) return 1;
    GtkWidget *dialog = gtk_file_chooser_dialog_new(
        "Choose files and folders to pin", NULL, GTK_FILE_CHOOSER_ACTION_OPEN,
        "_Cancel", GTK_RESPONSE_CANCEL, "_Choose", CHOOSE, NULL);
    GtkFileChooser *chooser = GTK_FILE_CHOOSER(dialog);
    gtk_file_chooser_set_select_multiple(chooser, TRUE);
    gtk_dialog_set_default_response(GTK_DIALOG(dialog), CHOOSE);
    gtk_dialog_set_response_sensitive(GTK_DIALOG(dialog), CHOOSE, FALSE);
    g_signal_connect(chooser, "selection-changed", G_CALLBACK(selection_changed), dialog);
    g_unix_fd_add(STDIN_FILENO, G_IO_HUP, parent_closed, dialog);

    int status = 0;
    if (gtk_dialog_run(GTK_DIALOG(dialog)) == CHOOSE) {
        GSList *paths = gtk_file_chooser_get_filenames(chooser);
        for (GSList *p = paths; p; p = p->next) {
            if (fwrite(p->data, strlen(p->data) + 1, 1, stdout) != 1) status = 1;
        }
        g_slist_free_full(paths, g_free);
        if (fflush(stdout) != 0) status = 1;
    }
    gtk_widget_destroy(dialog);
    return status;
}
