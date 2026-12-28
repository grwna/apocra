/* LD_PRELOAD for the Linux test binaries: refuse, as Windows does, to rename a
 * file or folder while this process has it, or a file inside it, open. Neither
 * Linux nor Wine enforces this for folders. */
#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int holds_open(const char *path) {
    DIR *fds = opendir("/proc/self/fd");
    if (!fds) return 0;
    size_t length = strlen(path);
    int found = 0;
    struct dirent *entry;
    while (!found && (entry = readdir(fds))) {
        if (entry->d_name[0] == '.' || atoi(entry->d_name) == dirfd(fds)) continue;
        char link[300], file[PATH_MAX];
        snprintf(link, sizeof link, "/proc/self/fd/%s", entry->d_name);
        ssize_t size = readlink(link, file, sizeof file - 1);
        if (size < 0) continue;
        file[size] = '\0';
        found = strncmp(file, path, length) == 0 && (file[length] == '/' || file[length] == '\0');
    }
    closedir(fds);
    return found;
}

int rename(const char *from, const char *to) {
    static int (*real_rename)(const char *, const char *);
    if (!real_rename) real_rename = dlsym(RTLD_NEXT, "rename");
    char path[PATH_MAX];
    struct stat info;
    if (lstat(from, &info) == 0 && realpath(from, path) && holds_open(path)) {
        errno = EACCES;
        return -1;
    }
    return real_rename(from, to);
}
