// count PROGRAM ARGS...: runs PROGRAM and prints, on stderr, the instructions that it and every process and thread it starts
// ran in user space: "instructions N". Exit status: PROGRAM's, or 125 when nothing true can be said: the counter can't be opened
// (perf_event_paranoid > 2, no hardware counters), it was not running all the time (shared with other counters, or a virtual
// machine's counters taken away), or a process PROGRAM started still runs 30 s after PROGRAM ended.
// A child's count is added only when the child ends. So this program becomes the reaper of everything PROGRAM starts
// (PR_SET_CHILD_SUBREAPER) and waits until all of it has ended before it reads: work moved into a process that outlives PROGRAM
// is counted all the same.
#include <linux/perf_event.h>
#include <errno.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "usage: count PROGRAM ARGS...\n");
        return 2;
    }
    // The child waits until its counter is open: the parent opens it for the child's pid, with inherit, so it follows forks and
    // threads, and enable_on_exec, so it starts at exec and the helper's own instructions are not counted. The children's counts
    // are added to it as they end.
    if (prctl(PR_SET_CHILD_SUBREAPER, 1) < 0) {
        perror("count: PR_SET_CHILD_SUBREAPER");
        return 125;
    }
    int go[2];
    if (pipe(go) < 0) {
        perror("count: pipe");
        return 125;
    }
    pid_t p = fork();
    if (p < 0) {
        perror("count: fork");
        return 125;
    }
    if (p == 0) {
        char c;
        close(go[1]);
        if (read(go[0], &c, 1) != 1)
            _exit(125);
        close(go[0]);
        execvp(argv[1], argv + 1);
        perror("count: exec");
        _exit(127);
    }
    close(go[0]);
    struct perf_event_attr a;
    memset(&a, 0, sizeof a);
    a.size = sizeof a;
    a.type = PERF_TYPE_HARDWARE;
    a.config = PERF_COUNT_HW_INSTRUCTIONS;
    a.disabled = 1;
    a.enable_on_exec = 1;
    a.inherit = 1;
    a.exclude_kernel = 1;
    a.exclude_hv = 1;
    a.read_format = PERF_FORMAT_TOTAL_TIME_ENABLED | PERF_FORMAT_TOTAL_TIME_RUNNING;
    int fd = (int)syscall(SYS_perf_event_open, &a, p, -1, -1, PERF_FLAG_FD_CLOEXEC);
    if (fd < 0) {
        perror("count: perf_event_open");
        kill(p, SIGKILL);
        waitpid(p, NULL, 0);
        return 125;
    }
    if (write(go[1], "g", 1) != 1) {
        perror("count: write");
        return 125;
    }
    close(go[1]);
    signal(SIGINT, SIG_IGN);
    int st = 0;
    while (waitpid(p, &st, 0) < 0) {
    }
    // Then everything that PROGRAM left behind, which now has this process as its parent.
    for (int left = 300;; left--) {
        pid_t q = waitpid(-1, NULL, WNOHANG);
        if (q < 0 && errno == ECHILD)
            break;
        if (q > 0)
            continue;
        if (!left) {
            fprintf(stderr, "count: a process that the program started still runs 30 s after it ended\n");
            kill(-p, SIGKILL);
            return 125;
        }
        usleep(100000);
    }
    struct {
        uint64_t n, enabled, running;
    } r;
    if (read(fd, &r, sizeof r) != (ssize_t)sizeof r) {
        perror("count: read");
        return 125;
    }
    if (r.running != r.enabled) {
        fprintf(stderr, "count: the counter ran %llu of %llu ns: shared or taken away, so the count is too small\n",
                (unsigned long long)r.running, (unsigned long long)r.enabled);
        return 125;
    }
    uint64_t n = r.n;
    fprintf(stderr, "instructions %llu\n", (unsigned long long)n);
    return WIFEXITED(st) ? WEXITSTATUS(st) : 128 + WTERMSIG(st);
}
