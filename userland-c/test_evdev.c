/* Copyright (c) 2026 tre4surehunter9
 * test_evdev: evdev (/dev/input/eventN) as programs see it, and memfd
 * seals (both are what Wayland's libraries need):
 *  1. /dev/input lists event0, and /proc/bus/input/devices describes it;
 *  2. the keyboard answers the EVIOC* ioctls as Linux's do: version, id,
 *     name, the event types and keys it sends, the keys down, repeat;
 *  3. a non-blocking read with nothing queued is EAGAIN, poll says not
 *     ready, reads smaller than an event are EINVAL;
 *  4. EVIOCGRAB: one open file at a time; EVIOCSCLOCKID takes the
 *     monotonic clock and refuses others;
 *  5. stat and fstat give the Linux device number (13, 64 + N);
 *  6. the mouse and tablet, when there are any, send what they should
 *     (relative moves; absolute axes with the screen's range);
 *  7. memfd seals: F_SEAL_SHRINK, _GROW, _WRITE and _SEAL refuse what
 *     they should, a memfd made without MFD_ALLOW_SEALING is sealed, and
 *     other files have no seals.
 * (The events themselves are checked by the usermode test kernel, which
 * can make keys and moves happen.) */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/input.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <limits.h>
#include <linux/netlink.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <time.h>
#include <unistd.h>

static int failures;

static void check(int ok, const char *what) {
    if (!ok) {
        printf("FAILED: %s (errno %d)\n", what, errno);
        failures++;
    }
}

#define LONG_BITS (8 * sizeof(long))
#define NLONGS(n) (((n) + LONG_BITS - 1) / LONG_BITS)

static int has_bit(const unsigned long *map, int n) {
    return (map[n / LONG_BITS] >> (n % LONG_BITS)) & 1;
}

static int listed(const char *name) {
    DIR *d = opendir("/dev/input");
    struct dirent *e;
    int found = 0;
    if (!d)
        return 0;
    while ((e = readdir(d)))
        if (strcmp(e->d_name, name) == 0)
            found = 1;
    closedir(d);
    return found;
}

static void keyboard(void) {
    int fd = open("/dev/input/event0", O_RDONLY | O_NONBLOCK | O_CLOEXEC);
    check(fd >= 0, "open /dev/input/event0");
    if (fd < 0)
        return;

    int version = 0;
    check(ioctl(fd, EVIOCGVERSION, &version) == 0 && version == EV_VERSION, "EVIOCGVERSION");
    struct input_id id;
    check(ioctl(fd, EVIOCGID, &id) == 0 && id.bustype == BUS_I8042, "EVIOCGID: an i8042 keyboard");
    char name[64] = {0};
    int n = ioctl(fd, EVIOCGNAME(sizeof name), name);
    check(n == (int)strlen(name) + 1 && strstr(name, "Keyboard"), "EVIOCGNAME");
    char tiny[4] = {0};
    check(ioctl(fd, EVIOCGNAME(sizeof tiny), tiny) == 4, "EVIOCGNAME copies at most the buffer");
    char uniq[16];
    check(ioctl(fd, EVIOCGUNIQ(sizeof uniq), uniq) < 0 && errno == ENOENT, "EVIOCGUNIQ: none");

    unsigned long types[NLONGS(EV_CNT)] = {0};
    check(ioctl(fd, EVIOCGBIT(0, sizeof types), types) > 0, "EVIOCGBIT(0)");
    check(has_bit(types, EV_SYN) && has_bit(types, EV_KEY) && has_bit(types, EV_REP), "sends EV_SYN, EV_KEY, EV_REP");
    check(!has_bit(types, EV_REL) && !has_bit(types, EV_ABS), "a keyboard has no axes");
    unsigned long keys[NLONGS(KEY_CNT)] = {0};
    n = ioctl(fd, EVIOCGBIT(EV_KEY, sizeof keys), keys);
    check(n == (int)sizeof keys, "EVIOCGBIT(EV_KEY) is KEY_CNT bits");
    int all_first = 1;
    for (int k = KEY_ESC; k <= KEY_D; k++)
        all_first &= has_bit(keys, k);
    check(all_first && has_bit(keys, KEY_A) && has_bit(keys, KEY_UP) && has_bit(keys, KEY_LEFTMETA),
          "sends the usual keys (what udev calls a keyboard)");
    check(!has_bit(keys, BTN_LEFT), "a keyboard has no mouse buttons");

    unsigned long down[NLONGS(KEY_CNT)];
    memset(down, 0xff, sizeof down);
    check(ioctl(fd, EVIOCGKEY(sizeof down), down) == (int)sizeof down, "EVIOCGKEY");
    int none = 1;
    for (size_t i = 0; i < NLONGS(KEY_CNT); i++)
        none &= down[i] == 0;
    check(none, "no keys down");
    unsigned int rep[2] = {0, 0};
    check(ioctl(fd, EVIOCGREP, rep) == 0 && rep[0] > 0 && rep[1] > 0, "EVIOCGREP");

    struct input_event ev[4];
    check(read(fd, ev, sizeof ev) < 0 && errno == EAGAIN, "nothing queued: EAGAIN");
    check(read(fd, ev, 10) < 0 && errno == EINVAL, "a read smaller than an event: EINVAL");
    struct pollfd p = {fd, POLLIN, 0};
    check(poll(&p, 1, 0) == 0, "poll: not readable");

    int clock = CLOCK_MONOTONIC;
    check(ioctl(fd, EVIOCSCLOCKID, &clock) == 0, "EVIOCSCLOCKID(CLOCK_MONOTONIC)");
    clock = CLOCK_PROCESS_CPUTIME_ID;
    check(ioctl(fd, EVIOCSCLOCKID, &clock) < 0 && errno == EINVAL, "EVIOCSCLOCKID refuses other clocks");

    int other = open("/dev/input/event0", O_RDONLY | O_NONBLOCK);
    check(other >= 0, "a second open file");
    check(ioctl(fd, EVIOCGRAB, (void *)1) == 0, "EVIOCGRAB");
    check(ioctl(other, EVIOCGRAB, (void *)1) < 0 && errno == EBUSY, "EVIOCGRAB again from another: EBUSY");
    check(ioctl(other, EVIOCGRAB, (void *)0) < 0 && errno == EINVAL, "releasing someone else's grab: EINVAL");
    check(ioctl(fd, EVIOCGRAB, (void *)0) == 0, "EVIOCGRAB released");
    check(ioctl(other, EVIOCGRAB, (void *)1) == 0, "then the other can grab");
    close(other); /* (closing lets the grab go) */
    check(ioctl(fd, EVIOCGRAB, (void *)1) == 0 && ioctl(fd, EVIOCGRAB, (void *)0) == 0, "a closed file's grab is gone");

    struct stat st, pst;
    check(fstat(fd, &st) == 0 && S_ISCHR(st.st_mode) && st.st_rdev == makedev(13, 64), "fstat: char device 13, 64");
    check(stat("/dev/input/event0", &pst) == 0 && S_ISCHR(pst.st_mode) && pst.st_rdev == makedev(13, 64),
          "stat: char device 13, 64");
    check(stat("/dev/null", &pst) == 0 && pst.st_rdev == makedev(1, 3), "stat /dev/null: 1, 3");
    close(fd);
}

static void pointers(void) {
    if (access("/dev/input/event1", F_OK) == 0) {
        int fd = open("/dev/input/event1", O_RDONLY | O_NONBLOCK);
        unsigned long types[NLONGS(EV_CNT)] = {0}, rel[NLONGS(REL_CNT)] = {0}, keys[NLONGS(KEY_CNT)] = {0};
        check(fd >= 0 && ioctl(fd, EVIOCGBIT(0, sizeof types), types) > 0 && has_bit(types, EV_REL), "the mouse moves");
        ioctl(fd, EVIOCGBIT(EV_REL, sizeof rel), rel);
        ioctl(fd, EVIOCGBIT(EV_KEY, sizeof keys), keys);
        check(has_bit(rel, REL_X) && has_bit(rel, REL_Y) && has_bit(rel, REL_WHEEL), "REL_X, REL_Y, REL_WHEEL");
        check(has_bit(keys, BTN_LEFT) && has_bit(keys, BTN_RIGHT) && !has_bit(keys, KEY_A), "mouse buttons, no keys");
        close(fd);
    }
    if (access("/dev/input/event2", F_OK) == 0) {
        int fd = open("/dev/input/event2", O_RDONLY | O_NONBLOCK);
        struct input_absinfo x = {0}, y = {0};
        check(fd >= 0 && ioctl(fd, EVIOCGABS(ABS_X), &x) == 0 && ioctl(fd, EVIOCGABS(ABS_Y), &y) == 0, "EVIOCGABS");
        check(x.minimum == 0 && x.maximum > 0 && y.maximum > 0, "the tablet's axes span the screen");
        struct input_absinfo z;
        check(ioctl(fd, EVIOCGABS(ABS_Z), &z) < 0 && errno == EINVAL, "no ABS_Z");
        close(fd);
    }
    check(open("/dev/input/event9", O_RDONLY) < 0 && errno == ENOENT, "no event9");
}


/* What libudev does with /sys: resolve /sys/dev/char/MAJ:MIN, read the
 * device's "subsystem" link (its last part) and its uevent. */
static int sys_read(const char *path, char *buf, size_t size) {
    FILE *f = fopen(path, "r");
    if (!f)
        return 0;
    size_t n = fread(buf, 1, size - 1, f);
    buf[n] = 0;
    fclose(f);
    return 1;
}

static int subsystem_is(const char *dev, const char *want) {
    char path[512], link[512];
    snprintf(path, sizeof path, "%s/subsystem", dev);
    ssize_t n = readlink(path, link, sizeof link - 1);
    if (n <= 0)
        return 0;
    link[n] = 0;
    const char *base = strrchr(link, '/');
    char real[512];
    return strcmp(base ? base + 1 : link, want) == 0 && realpath(path, real) && strcmp(real + strlen(real) - strlen(want), want) == 0;
}

static void sysfs(void) {
    char real[PATH_MAX], buf[1024];
    check(realpath("/sys/dev/char/13:64", real) && strcmp(real, "/sys/devices/virtual/input/input0/event0") == 0,
          "/sys/dev/char/13:64 is event0's device");
    check(subsystem_is(real, "input"), "its subsystem is input");
    check(sys_read("/sys/dev/char/13:64/uevent", buf, sizeof buf) && strstr(buf, "MAJOR=13\n") && strstr(buf, "MINOR=64\n") &&
              strstr(buf, "DEVNAME=input/event0\n"),
          "its uevent: MAJOR, MINOR, DEVNAME");
    check(sys_read("/sys/dev/char/13:64/dev", buf, sizeof buf) && strcmp(buf, "13:64\n") == 0, "its dev");
    check(realpath("/sys/class/input/event0/device", real) && strcmp(real, "/sys/devices/virtual/input/input0") == 0,
          "event0's parent is input0");
    check(sys_read("/sys/class/input/input0/name", buf, sizeof buf) && strcmp(buf, "PalladiumOS Keyboard\n") == 0, "input0's name");
    check(sys_read("/sys/class/input/input0/capabilities/ev", buf, sizeof buf) && strcmp(buf, "120013\n") == 0,
          "input0's capabilities/ev");
    check(sys_read("/sys/class/input/input0/capabilities/key", buf, sizeof buf) && strlen(buf) > 10, "capabilities/key");
    check(sys_read("/sys/class/input/input0/uevent", buf, sizeof buf) && strstr(buf, "NAME=\"PalladiumOS Keyboard\"") && strstr(buf, "EV=120013"),
          "input0's uevent");
    check(sys_read("/sys/class/input/input0/id/bustype", buf, sizeof buf) && strcmp(buf, "0011\n") == 0, "id/bustype");

    /* udev's monitor: a uevent netlink socket (nothing ever comes). */
    int s = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC | SOCK_NONBLOCK, NETLINK_KOBJECT_UEVENT);
    check(s >= 0, "a NETLINK_KOBJECT_UEVENT socket");
    struct sockaddr_nl nl = {.nl_family = AF_NETLINK, .nl_groups = 1};
    check(bind(s, (struct sockaddr *)&nl, sizeof nl) == 0, "bound to its group");
    check(recv(s, buf, sizeof buf, 0) < 0 && errno == EAGAIN, "no events");
    close(s);
}

static void proc_devices(void) {
    FILE *f = fopen("/proc/bus/input/devices", "r");
    check(f != NULL, "/proc/bus/input/devices");
    if (!f)
        return;
    char buf[4096];
    size_t n = fread(buf, 1, sizeof buf - 1, f);
    buf[n] = 0;
    fclose(f);
    check(strstr(buf, "N: Name=\"PalladiumOS Keyboard\"") != NULL, "lists the keyboard");
    check(strstr(buf, "H: Handlers=sysrq kbd event0") != NULL, "with its event0");
    check(strstr(buf, "B: EV=120013") != NULL, "and its event types (SYN KEY MSC LED REP)");
}

static void seals(void) {
    int fd = memfd_create("seals", MFD_ALLOW_SEALING | MFD_CLOEXEC);
    check(fd >= 0, "memfd_create(MFD_ALLOW_SEALING)");
    char page[4096];
    memset(page, 'x', sizeof page);
    check(write(fd, page, sizeof page) == sizeof page, "write a page");
    check(fcntl(fd, F_GET_SEALS) == 0, "no seals yet");
    check(fcntl(fd, F_ADD_SEALS, F_SEAL_SHRINK | F_SEAL_GROW) == 0, "F_ADD_SEALS shrink, grow");
    check(fcntl(fd, F_GET_SEALS) == (F_SEAL_SHRINK | F_SEAL_GROW), "F_GET_SEALS");
    check(ftruncate(fd, 8192) < 0 && errno == EPERM, "F_SEAL_GROW: no growing");
    check(ftruncate(fd, 100) < 0 && errno == EPERM, "F_SEAL_SHRINK: no shrinking");
    check(ftruncate(fd, 4096) == 0, "the same size is fine");
    check(pwrite(fd, "ab", 2, 10) == 2, "writing inside it is fine");
    check(pwrite(fd, "ab", 2, 4095) < 0 && errno == EPERM, "writing past the end grows it: EPERM");
    check(lseek(fd, 0, SEEK_END) == 4096 && write(fd, "z", 1) < 0 && errno == EPERM, "appending: EPERM");
    char *m = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    check(m != MAP_FAILED && m[10] == 'a', "a shared writable mapping");
    if (m != MAP_FAILED)
        munmap(m, 4096);
    check(fcntl(fd, F_ADD_SEALS, F_SEAL_WRITE) == 0, "F_ADD_SEALS write");
    check(pwrite(fd, "c", 1, 0) < 0 && errno == EPERM, "F_SEAL_WRITE: no writing");
    check(mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) == MAP_FAILED && errno == EPERM,
          "F_SEAL_WRITE: no shared writable mapping");
    m = mmap(NULL, 4096, PROT_READ, MAP_SHARED, fd, 0);
    check(m != MAP_FAILED && m[11] == 'b', "reading it still works");
    if (m != MAP_FAILED)
        munmap(m, 4096);
    check(fcntl(fd, F_ADD_SEALS, F_SEAL_SEAL) == 0, "F_ADD_SEALS seal");
    check(fcntl(fd, F_ADD_SEALS, F_SEAL_FUTURE_WRITE) < 0 && errno == EPERM, "F_SEAL_SEAL: no more seals");
    check(fcntl(fd, F_ADD_SEALS, 0x100) < 0 && errno == EINVAL, "unknown seals: EINVAL");
    int dup_fd = dup(fd);
    check(fcntl(dup_fd, F_GET_SEALS) == (F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_WRITE | F_SEAL_SEAL), "a dup sees the seals");
    close(dup_fd);
    close(fd);

    fd = memfd_create("sealed", 0);
    check(fd >= 0 && fcntl(fd, F_GET_SEALS) == F_SEAL_SEAL, "without MFD_ALLOW_SEALING: F_SEAL_SEAL");
    check(fcntl(fd, F_ADD_SEALS, F_SEAL_GROW) < 0 && errno == EPERM, "so no seals can be added");
    close(fd);

    fd = open("/tmp/evdev-seals", O_RDWR | O_CREAT | O_TRUNC, 0600);
    check(fd >= 0 && fcntl(fd, F_GET_SEALS) < 0 && errno == EINVAL, "other files: no seals (EINVAL)");
    close(fd);
    unlink("/tmp/evdev-seals");
}

int main(void) {
    check(listed("event0"), "/dev/input lists event0");
    keyboard();
    pointers();
    proc_devices();
    sysfs();
    seals();
    if (failures) {
        printf("%d checks failed\n", failures);
        return 1;
    }
    printf("all checks passed\n");
    return 0;
}
