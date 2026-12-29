// Files in memory count as memory: whoever fills them gets an error and can go on, and nothing moves in or out.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/shm.h>
#include <sys/stat.h>
#include <sys/statfs.h>
#include <sys/wait.h>
#include <unistd.h>
#define MIB (1L << 20)
static char b[MIB];
static long fill(int fd) {
	long n = 0, r;
	while ((r = write(fd, b, MIB)) > 0) n += r;
	return errno == ENOSPC ? n : -errno;
}
// Touch all of `p` in a child and give it back. The signal that ended the child, or 0.
static int touch(char *p, long n) {
	int st;
	if (!fork()) {
		for (long i = 0; i < n; i += 4096) p[i] = 1;
		_exit(0);
	}
	wait(&st);
	if (shmdt(p)) munmap(p, n);
	return WIFSIGNALED(st) ? WTERMSIG(st) : 0;
}
// Children that cut memory nobody touches into as many mappings as they get, and stay. How many mappings all have.
static long cut(int children) {
	int up[2], down[2];
	long all = 0, n;
	pipe(up), pipe(down);
	for (int i = 0; i < children; i++)
		if (!fork()) {
			close(down[1]);
			char *p = mmap(0, 65536 * 4096L, 0, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
			for (n = 0; n < 32000 && !mprotect(p + (2 * n + 1) * 4096, 4096, 1); n++);
			// Whoever is refused can still take it all away.
			long r = n < 32000 && (errno != ENOMEM || (i % 2 == 0 && munmap(p, 65536 * 4096L))) ? -1000000000 : 2 * n;
			write(up[1], &r, sizeof r), close(up[1]);
			read(down[0], &r, 1);
			_exit(0);
		}
	close(up[1]);
	while (read(up[0], &n, sizeof n) > 0) all += n;
	close(down[0]), close(down[1]), close(up[0]);
	while (wait(0) > 0);
	return all;
}
#define T(c) do { if (!(c)) printf("line %d: %s (errno %d)\n", __LINE__, #c, errno); } while (0)
int main(int argc, char **argv) {
	if (!strcmp(argv[1], "true")) return 0;
	if (argc > 2) {
		// The list of mappings is memory too: 48 bytes each.
		for (int i = 0, st, tries = 0; i < 2;) {
			if (!fork()) {
				long n = cut(100), most = 2 * atol(argv[1]) * MIB;
				if (n < 0 || n * 48 > most) printf("%ld mappings\n", n);
				fflush(stdout), _exit(0);
			}
			// At the limit whoever wants the next page is ended, and that may be the one that only counts: then again.
			if (wait(&st) > 0 && st == 0) i++;
			else if (++tries > 50 || (WIFSIGNALED(st) && WTERMSIG(st) != SIGKILL)) return printf("no result, last %x\n", st), 1;
			else usleep(20000);
		}
		return 0;
	}
	long mem = atol(argv[1]) * MIB, n;
	memset(b, 7, MIB);
	struct statfs s, t;
	statfs("/dev/shm", &s), statfs("/", &t);
	T(s.f_blocks * 4096 < mem && t.f_blocks * 4096 > mem);

	int fd = open("/dev/shm/x", O_RDWR | O_CREAT, 0644);
	T((n = fill(fd)) > mem / 2 && n < mem);
	statfs("/dev/shm", &s);
	T(s.f_bfree < 256);
	// Memory is shared with everything else, and programs still start.
	T(touch(mmap(0, mem / 2, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), mem / 2) == SIGKILL);
	int st;
	if (!fork()) execl("/t", "/t", "true", NULL), _exit(1);
	T(wait(&st) > 0 && st == 0);
	T(posix_fallocate(fd, 0, mem) == ENOSPC);
	ftruncate(fd, 0);
	T(touch(mmap(0, mem / 2, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), mem / 2) == 0);

	// The same without a name.
	int m = memfd_create("m", 0);
	T((n = fill(m)) > mem / 2 && n < mem);
	close(m);
	T(touch(mmap(0, mem, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0), mem) != 0);
	int id = shmget(IPC_PRIVATE, mem, 0600);
	if (id >= 0) {
		T(touch(shmat(id, 0, 0), mem) != 0);
		shmctl(id, IPC_RMID, 0);
	}

	// Disk is not memory.
	int d = open("/tmp/x", O_RDWR | O_CREAT, 0644);
	for (n = 0; n < mem + 8 * MIB; n += MIB) T(write(d, b, MIB) == MIB);
	T(touch(mmap(0, mem / 2, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), mem / 2) == 0);

	T(rename("/tmp/x", "/dev/shm/y") < 0 && errno == EXDEV);
	T(rename("/dev/shm/x", "/tmp/y") < 0 && errno == EXDEV);
	T(link("/tmp/x", "/dev/shm/y") < 0 && errno == EXDEV);
	T(rename("/dev/shm", "/dev/other") < 0 && errno == EBUSY);
	T(rename("/tmp/x", "/tmp/z") == 0 && rename("/dev/shm/x", "/dev/shm/z") == 0);
	T(mkdir("/dev/shm/d", 0755) == 0 && rename("/dev/shm/z", "/dev/shm/d/z") == 0);
	struct stat a, c;
	stat("/dev/shm/d/z", &a), stat("/tmp/z", &c);
	T(a.st_dev != c.st_dev);
	unlink("/dev/shm/d/z"), rmdir("/dev/shm/d");
	T(rmdir("/dev/shm") < 0 && errno == EBUSY);
	puts("done");
}
