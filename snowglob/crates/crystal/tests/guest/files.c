#include "t.h"
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    char d[] = "/tmp/tXXXXXX", b[256];
    assert(mkdtemp(d)); assert(!chdir(d));
    int f;
    P(f = open("a", O_RDWR | O_CREAT | O_EXCL, 0640));
    P(open("a", O_RDWR | O_CREAT | O_EXCL, 0640));
    P(write(f, "hello world", 11));
    P(lseek(f, 6, SEEK_SET)); P(read(f, b, 100)); P(memcmp(b, "world", 5));
    P(pread(f, b, 3, 1)); P(memcmp(b, "ell", 3)); P(pread(f, b, 3, -1));
    P(lseek(f, -1, SEEK_SET)); P(lseek(f, 99, SEEK_DATA));
    struct stat st; P(fstat(f, &st)); P(st.st_size); P(st.st_mode); P(st.st_nlink); P(st.st_blksize);
    P(ftruncate(f, 5000)); P(lseek(f, 0, SEEK_END)); P(ftruncate(f, 3)); P(pread(f, b, 100, 0));
    P(ftruncate(f, -1)); P(posix_fallocate(f, 0, 9000)); P(fstat(f, &st)); P(st.st_size);
    P(link("a", "b")); P(link("a", "b")); P(stat("b", &st)); P(st.st_nlink);
    P(symlink("a", "l")); P(readlink("l", b, 256)); P(lstat("l", &st)); P(S_ISLNK(st.st_mode)); P(st.st_size); P(readlink("a", b, 9));
    P(open("l", O_RDONLY | O_NOFOLLOW)); P(open("a", O_DIRECTORY)); P(open("a/x", O_RDONLY)); P(open("none", O_RDONLY)); P(open("", O_RDONLY));
    P(symlink("loop", "loop")); P(open("loop", O_RDONLY));
    P(mkdir("d", 0755)); P(mkdir("d", 0755)); P(rmdir("a")); P(unlink("d")); P(open("d", O_WRONLY)); P(read(open("d", O_RDONLY), b, 1));
    P(rename("a", "d/a")); P(rename("d", "d/e")); P(rmdir("d")); P(rename("d", "e")); P(access("e/a", F_OK)); P(access("d", F_OK));
    P(rename("nope", "x")); P(unlinkat(AT_FDCWD, "e", AT_REMOVEDIR));
    P(renameat2(AT_FDCWD, "b", AT_FDCWD, "l", RENAME_NOREPLACE));
    struct iovec v[3] = {{"ab", 2}, {"", 0}, {"cde", 3}}; int g = open("v", O_RDWR | O_CREAT | O_APPEND, 0600);
    P(writev(g, v, 3)); P(writev(g, v, -1)); P(lseek(g, 0, SEEK_SET)); P(write(g, "Z", 1)); P(pread(g, b, 10, 0)); P(memcmp(b, "abcdeZ", 6));
    P(fcntl(g, F_GETFL) & (O_APPEND | O_ACCMODE)); P(fcntl(g, F_SETFL, 0)); P(fcntl(g, F_GETFL) & O_APPEND); P(fcntl(g, F_GETFD)); P(fcntl(g, F_SETFD, 1)); P(fcntl(g, F_GETFD));
    int h = fcntl(g, F_DUPFD, 50); P(h); P(fcntl(h, F_GETFD)); P(dup2(g, g) == g); P(dup2(99, 1)); P(dup3(g, g, 0)); P(close(h)); P(close(h));
    P(write(open("v", O_RDONLY), "x", 1)); P(read(open("v", O_WRONLY), b, 1)); P(write(g, (void *)8, 5)); P(lseek(g, 0, SEEK_SET)); P(read(g, (void *)8, 5)); P(write(g, (void *)8, 0));
    struct timespec ts[2] = {{100, 5}, {200, 7}}; P(futimens(g, ts)); P(fstat(g, &st)); P(st.st_mtim.tv_sec); P(st.st_mtim.tv_nsec); P(st.st_atim.tv_sec);
    P(chmod("v", 0400)); P(stat("v", &st)); P(st.st_mode & 07777);
    DIR *D = opendir("."); struct dirent *e; int n = 0, dirs = 0; while ((e = readdir(D))) { n++; dirs += e->d_type == DT_DIR; } P(n); P(dirs);
    rewinddir(D); while ((e = readdir(D))) { if (e->d_name[0] != '.') unlink(e->d_name); } rewinddir(D); n = 0; while ((e = readdir(D))) n++; P(n); closedir(D);
    int m = open("m", O_RDWR | O_CREAT, 0600); P(ftruncate(m, 8192)); char *p = mmap(0, 8192, 3, MAP_SHARED, m, 0), *q = mmap(0, 8192, 3, MAP_PRIVATE, m, 0);
    p[10] = 'S'; P(q[10]); q[4096] = 'Q'; P(p[4096]); P(pread(m, b, 1, 10)); P(b[0]); P(pwrite(m, "W", 1, 11)); P(p[11]); P(q[11]); P(msync(p, 8192, MS_SYNC)); P(msync(p, 8192, 5));
    P(munmap(p, 8192)); P(munmap(q + 1, 5)); P(mmap(0, 0, 3, MAP_PRIVATE, m, 0) == MAP_FAILED); P(mmap(0, 4096, 3, MAP_PRIVATE, m, 5) == MAP_FAILED);
    struct flock fl = {F_WRLCK, SEEK_SET, 0, 10}; P(fcntl(m, F_SETLK, &fl)); if (!fork()) { P(fcntl(m, F_SETLK, &fl)); P(fcntl(m, F_GETLK, &fl)); P(fl.l_type); P(fl.l_pid == getppid()); fl.l_type = F_RDLCK; fl.l_start = 10; P(fcntl(m, F_SETLK, &fl)); _exit(0); } wait(0);
    P(getcwd(b, 3)); P(getcwd(b, 256) != 0); P(strcmp(b, d)); P(unlink("m")); P(unlink("e/a")); P(rmdir("e")); P(chdir("/")); P(rmdir(d));
    P(read(-1, b, 1)); P(read(1000000, b, 1)); P(close(-1)); P(fsync(m)); P(fsync(-1));
}
