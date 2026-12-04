/* Copyright (c) 2026 tre4surehunter9
 * test_init: what an init (PID 1: openrc-init) relies on, run as the init
 * by the usermode test kernel (process::run_init):
 *  1. an orphan (its parent gone) gets the init as its parent, and the
 *     init's wait reaps it;
 *  2. signals the init doesn't handle, from another process, are dropped:
 *     SIGKILL and SIGTERM don't end it;
 *  3. a signal it does handle reaches it.
 * Writes "all checks passed" to /tmp/init.out. */
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static int failures;
static FILE *out;
static volatile sig_atomic_t got_usr1;

static void check(int ok, const char *what) {
    if (!ok) {
        fprintf(out, "FAILED: %s (errno %d)\n", what, errno);
        failures++;
    }
}

static void on_usr1(int sig) {
    (void)sig;
    got_usr1 = 1;
}

static void nap(long ms) {
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000};
    nanosleep(&t, NULL);
}

int main(void) {
    out = fopen("/tmp/init.out", "w");
    if (!out)
        return 2;
    pid_t me = getpid();

    /* 1. An orphan comes to the init. */
    pid_t child = fork();
    if (child == 0) {
        if (fork() == 0) {
            nap(100); /* (its parent is gone by then) */
            _exit(getppid() == me ? 7 : 8);
        }
        _exit(0);
    }
    int st, seen_child = 0, seen_orphan = 0;
    for (int i = 0; i < 2; i++) {
        pid_t p = waitpid(-1, &st, 0);
        if (p == child && WIFEXITED(st) && WEXITSTATUS(st) == 0)
            seen_child = 1;
        else if (p > 0 && WIFEXITED(st))
            seen_orphan = WEXITSTATUS(st);
    }
    check(seen_child, "the child reaped");
    check(seen_orphan == 7, "the orphan's parent is the init, which reaps it");

    /* 2. SIGKILL and SIGTERM from another process: dropped. */
    child = fork();
    if (child == 0) {
        kill(me, SIGKILL);
        kill(me, SIGTERM);
        _exit(0);
    }
    check(waitpid(child, &st, 0) == child && WIFEXITED(st), "the killer ran");
    nap(50);
    check(1, "still here after SIGKILL and SIGTERM");

    /* 3. A signal it handles reaches it. */
    signal(SIGUSR1, on_usr1);
    child = fork();
    if (child == 0) {
        kill(me, SIGUSR1);
        _exit(0);
    }
    waitpid(child, &st, 0);
    for (int i = 0; i < 50 && !got_usr1; i++)
        nap(10);
    check(got_usr1, "SIGUSR1 (handled) delivered");

    if (failures)
        fprintf(out, "%d checks failed\n", failures);
    else
        fprintf(out, "all checks passed\n");
    fclose(out);
    return failures ? 1 : 0;
}
