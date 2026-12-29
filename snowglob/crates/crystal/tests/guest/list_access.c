// Listing a directory is an access, which a watcher of it and of its parent hears.
#define _GNU_SOURCE
#include <dirent.h>
#include <stdio.h>
#include <sys/inotify.h>
#include <sys/stat.h>
#include <unistd.h>
static void heard(int in) {
    char b[4096] __attribute__((aligned(8)));
    int n = read(in, b, sizeof b);
    for (int at = 0; at < n;) {
        struct inotify_event *e = (void *)(b + at);
        printf(" %d:%x:%s", e->wd, e->mask, e->len ? e->name : "");
        at += sizeof *e + e->len;
    }
    puts("");
}
int main(void) {
    mkdir("/tmp/w", 0755), mkdir("/tmp/w/d", 0755);
    int in = inotify_init1(IN_NONBLOCK);
    inotify_add_watch(in, "/tmp/w", IN_ACCESS);
    inotify_add_watch(in, "/tmp/w/d", IN_ACCESS);
    DIR *d = opendir("/tmp/w/d");
    printf("opened:");
    heard(in);
    while (readdir(d)) {}
    printf("listed:");
    heard(in);
    rewinddir(d);
    while (readdir(d)) {}
    closedir(d);
    printf("again:");
    heard(in);
    return 0;
}
