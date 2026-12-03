/* Copyright (c) 2026 tre4surehunter9
 * test_drm: /dev/dri/card0 (DRM/KMS) as libdrm and Weston use it:
 *  1. VERSION, GET_CAP (dumb buffers, monotonic timestamps), the device
 *     number (226, 0); atomic modesetting refused (programs fall back);
 *  2. GETRESOURCES: one CRTC, connector and encoder; the connector is
 *     connected with one mode, the screen's size at 60 Hz;
 *  3. a dumb buffer: CREATE_DUMB, MAP_DUMB, mmap, drawn into;
 *  4. ADDFB2 (XRGB8888), SETCRTC shows it (GETCRTC reports it): without a
 *     virtio GPU its pixels are copied onto the screen (read back through
 *     /dev/fb0); with one it's shown as it is (a resource of the device,
 *     which /dev/fb0 doesn't see: it keeps the console's);
 *  5. PAGE_FLIP with an event: the event is read from the file (poll says
 *     so first), with the user data, and flips are paced to about 60 a
 *     second; WAIT_VBLANK answers;
 *  6. only the master changes what's shown; SETCRTC with no framebuffer
 *     gives the screen back; RMFB, DESTROY_DUMB;
 *  7. universal planes: the primary plane and (with a virtio GPU) the
 *     cursor plane, each with its "type"; the cursor shown from a 64x64
 *     dumb buffer, moved (CURSOR, CURSOR2) and hidden.
 * The structs are Linux's (drm.h, drm_mode.h), written out here. */
#define _GNU_SOURCE
#include <errno.h>
#include <limits.h>
#include <stdlib.h>
#include <fcntl.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <time.h>
#include <unistd.h>

struct drm_version {
    int version_major, version_minor, version_patchlevel;
    size_t name_len;
    char *name;
    size_t date_len;
    char *date;
    size_t desc_len;
    char *desc;
};
struct drm_get_cap { uint64_t capability, value; };
struct drm_set_client_cap { uint64_t capability, value; };
struct drm_mode_card_res {
    uint64_t fb_id_ptr, crtc_id_ptr, connector_id_ptr, encoder_id_ptr;
    uint32_t count_fbs, count_crtcs, count_connectors, count_encoders;
    uint32_t min_width, max_width, min_height, max_height;
};
struct drm_mode_modeinfo {
    uint32_t clock;
    uint16_t hdisplay, hsync_start, hsync_end, htotal, hskew;
    uint16_t vdisplay, vsync_start, vsync_end, vtotal, vscan;
    uint32_t vrefresh, flags, type;
    char name[32];
};
struct drm_mode_crtc {
    uint64_t set_connectors_ptr;
    uint32_t count_connectors, crtc_id, fb_id, x, y, gamma_size, mode_valid;
    struct drm_mode_modeinfo mode;
};
struct drm_mode_get_encoder { uint32_t encoder_id, encoder_type, crtc_id, possible_crtcs, possible_clones; };
struct drm_mode_get_connector {
    uint64_t encoders_ptr, modes_ptr, props_ptr, prop_values_ptr;
    uint32_t count_modes, count_props, count_encoders, encoder_id, connector_id, connector_type, connector_type_id;
    uint32_t connection, mm_width, mm_height, subpixel, pad;
};
struct drm_mode_create_dumb { uint32_t height, width, bpp, flags, handle, pitch; uint64_t size; };
struct drm_mode_map_dumb { uint32_t handle, pad; uint64_t offset; };
struct drm_mode_destroy_dumb { uint32_t handle; };
struct drm_mode_fb_cmd2 {
    uint32_t fb_id, width, height, pixel_format, flags;
    uint32_t handles[4], pitches[4], offsets[4];
    uint64_t modifier[4];
};
struct drm_mode_crtc_page_flip { uint32_t crtc_id, fb_id, flags, reserved; uint64_t user_data; };
struct drm_event_vblank { uint32_t type, length; uint64_t user_data; uint32_t tv_sec, tv_usec, sequence, crtc_id; };
union drm_wait_vblank {
    struct { uint32_t type, sequence; unsigned long signal; } request;
    struct { uint32_t type, sequence; long tval_sec, tval_usec; } reply;
};

#define DRM_IOWR(nr, type) _IOWR('d', nr, type)
#define DRM_IOCTL_VERSION DRM_IOWR(0x00, struct drm_version)
#define DRM_IOCTL_GET_CAP DRM_IOWR(0x0c, struct drm_get_cap)
#define DRM_IOCTL_SET_CLIENT_CAP _IOW('d', 0x0d, struct drm_set_client_cap)
#define DRM_IOCTL_SET_MASTER _IO('d', 0x1e)
#define DRM_IOCTL_DROP_MASTER _IO('d', 0x1f)
#define DRM_IOCTL_WAIT_VBLANK DRM_IOWR(0x3a, union drm_wait_vblank)
#define DRM_IOCTL_MODE_GETRESOURCES DRM_IOWR(0xA0, struct drm_mode_card_res)
#define DRM_IOCTL_MODE_GETCRTC DRM_IOWR(0xA1, struct drm_mode_crtc)
#define DRM_IOCTL_MODE_SETCRTC DRM_IOWR(0xA2, struct drm_mode_crtc)
#define DRM_IOCTL_MODE_GETENCODER DRM_IOWR(0xA6, struct drm_mode_get_encoder)
#define DRM_IOCTL_MODE_GETCONNECTOR DRM_IOWR(0xA7, struct drm_mode_get_connector)
#define DRM_IOCTL_MODE_RMFB DRM_IOWR(0xAF, unsigned int)
#define DRM_IOCTL_MODE_PAGE_FLIP DRM_IOWR(0xB0, struct drm_mode_crtc_page_flip)
#define DRM_IOCTL_MODE_CREATE_DUMB DRM_IOWR(0xB2, struct drm_mode_create_dumb)
#define DRM_IOCTL_MODE_MAP_DUMB DRM_IOWR(0xB3, struct drm_mode_map_dumb)
#define DRM_IOCTL_MODE_DESTROY_DUMB DRM_IOWR(0xB4, struct drm_mode_destroy_dumb)
#define DRM_IOCTL_MODE_ADDFB2 DRM_IOWR(0xB8, struct drm_mode_fb_cmd2)
struct drm_mode_get_plane_res { uint64_t plane_id_ptr; uint32_t count_planes, pad; };
struct drm_mode_obj_get_properties { uint64_t props_ptr, prop_values_ptr; uint32_t count_props, obj_id, obj_type, pad; };
struct drm_mode_cursor { uint32_t flags, crtc_id; int32_t x, y; uint32_t width, height, handle; };
struct drm_mode_cursor2 { uint32_t flags, crtc_id; int32_t x, y; uint32_t width, height, handle; int32_t hot_x, hot_y; };
#define DRM_IOCTL_MODE_GETPLANERESOURCES DRM_IOWR(0xB5, struct drm_mode_get_plane_res)
#define DRM_IOCTL_MODE_OBJ_GETPROPERTIES DRM_IOWR(0xB9, struct drm_mode_obj_get_properties)
#define DRM_IOCTL_MODE_CURSOR DRM_IOWR(0xA3, struct drm_mode_cursor)
#define DRM_IOCTL_MODE_CURSOR2 DRM_IOWR(0xBB, struct drm_mode_cursor2)
#define DRM_FORMAT_XRGB8888 0x34325258

static int failures;

static void check(int ok, const char *what) {
    if (!ok) {
        printf("FAILED: %s (errno %d)\n", what, errno);
        failures++;
    }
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

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

int main(void) {
    _Static_assert(sizeof(struct drm_version) == 64, "drm_version");
    _Static_assert(sizeof(struct drm_mode_modeinfo) == 68, "modeinfo");
    _Static_assert(sizeof(struct drm_mode_crtc) == 104, "drm_mode_crtc");
    _Static_assert(sizeof(struct drm_mode_get_connector) == 80, "get_connector");
    _Static_assert(sizeof(struct drm_mode_fb_cmd2) == 104, "fb_cmd2");

    int fd = open("/dev/dri/card0", O_RDWR | O_CLOEXEC);
    check(fd >= 0, "open /dev/dri/card0");
    if (fd < 0)
        return 1;
    struct stat st;
    check(fstat(fd, &st) == 0 && S_ISCHR(st.st_mode) && st.st_rdev == makedev(226, 0), "char device 226, 0");
    char real[PATH_MAX], buf[512];
    check(realpath("/sys/dev/char/226:0", real) && strcmp(real, "/sys/devices/virtual/drm/card0") == 0, "/sys/dev/char/226:0");
    check(subsystem_is(real, "drm"), "card0's subsystem is drm");
    check(sys_read("/sys/class/drm/card0/uevent", buf, sizeof buf) && strstr(buf, "DEVNAME=dri/card0\n") && strstr(buf, "DEVTYPE=drm_minor\n"),
          "card0's uevent");
    check(sys_read("/sys/class/drm/card0-Virtual-1/status", buf, sizeof buf) && strcmp(buf, "connected\n") == 0, "the connector's status");

    char name[32] = {0};
    struct drm_version v = {.name_len = sizeof name - 1, .name = name};
    check(ioctl(fd, DRM_IOCTL_VERSION, &v) == 0 && strcmp(name, "palladium") == 0 && v.name_len == 9, "VERSION");
    struct drm_get_cap cap = {.capability = 1};
    check(ioctl(fd, DRM_IOCTL_GET_CAP, &cap) == 0 && cap.value == 1, "DRM_CAP_DUMB_BUFFER");
    cap.capability = 6;
    check(ioctl(fd, DRM_IOCTL_GET_CAP, &cap) == 0 && cap.value == 1, "DRM_CAP_TIMESTAMP_MONOTONIC");
    struct drm_set_client_cap cc = {.capability = 3, .value = 1};
    check(ioctl(fd, DRM_IOCTL_SET_CLIENT_CAP, &cc) < 0, "atomic modesetting refused");

    uint32_t crtc = 0, conn = 0, enc = 0;
    struct drm_mode_card_res res = {0};
    check(ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res) == 0, "GETRESOURCES (counts)");
    check(res.count_crtcs == 1 && res.count_connectors == 1 && res.count_encoders == 1 && res.count_fbs == 0, "one of each");
    res.crtc_id_ptr = (uintptr_t)&crtc;
    res.connector_id_ptr = (uintptr_t)&conn;
    res.encoder_id_ptr = (uintptr_t)&enc;
    check(ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res) == 0 && crtc && conn && enc, "GETRESOURCES (ids)");

    struct drm_mode_modeinfo mode;
    uint32_t conn_enc = 0;
    struct drm_mode_get_connector gc = {.connector_id = conn};
    check(ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &gc) == 0 && gc.count_modes == 1 && gc.connection == 1, "connector connected, one mode");
    gc.modes_ptr = (uintptr_t)&mode;
    gc.encoders_ptr = (uintptr_t)&conn_enc;
    check(ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &gc) == 0 && conn_enc == enc, "GETCONNECTOR (mode, encoder)");
    check(mode.vrefresh == 60 && mode.hdisplay >= 640 && mode.vdisplay >= 480, "the mode: the screen at 60 Hz");
    struct drm_mode_get_encoder ge = {.encoder_id = enc};
    check(ioctl(fd, DRM_IOCTL_MODE_GETENCODER, &ge) == 0 && ge.possible_crtcs == 1 && ge.crtc_id == crtc, "GETENCODER");

    /* A virtio GPU (it has the cursor plane) shows framebuffers directly. */
    int direct = 0;
    {
        int probe = open("/dev/dri/card0", O_RDWR | O_CLOEXEC);
        struct drm_set_client_cap upc = {.capability = 2, .value = 1};
        uint32_t ids[4];
        struct drm_mode_get_plane_res r = {.plane_id_ptr = (uintptr_t)ids, .count_planes = 4};
        if (probe >= 0 && ioctl(probe, DRM_IOCTL_SET_CLIENT_CAP, &upc) == 0 && ioctl(probe, DRM_IOCTL_MODE_GETPLANERESOURCES, &r) == 0)
            direct = r.count_planes == 2;
        close(probe);
    }

    uint32_t w = mode.hdisplay, h = mode.vdisplay;
    uint32_t handles[2], fbs[2], pitches[2];
    uint32_t *pixels[2];
    for (int i = 0; i < 2; i++) {
        struct drm_mode_create_dumb cd = {.width = w, .height = h, .bpp = 32};
        check(ioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &cd) == 0 && cd.handle && cd.pitch >= w * 4 && cd.size >= (uint64_t)cd.pitch * h,
              "CREATE_DUMB");
        struct drm_mode_map_dumb md = {.handle = cd.handle};
        check(ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &md) == 0, "MAP_DUMB");
        pixels[i] = mmap(NULL, cd.size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, md.offset);
        check(pixels[i] != MAP_FAILED, "mmap the dumb buffer");
        if (pixels[i] == MAP_FAILED)
            return 1;
        uint32_t color = i == 0 ? 0x00336699 : 0x00cc4411;
        for (uint32_t y = 0; y < h; y++)
            for (uint32_t x = 0; x < w; x++)
                pixels[i][y * (cd.pitch / 4) + x] = color;
        struct drm_mode_fb_cmd2 f = {.width = w, .height = h, .pixel_format = DRM_FORMAT_XRGB8888};
        f.handles[0] = cd.handle;
        f.pitches[0] = cd.pitch;
        check(ioctl(fd, DRM_IOCTL_MODE_ADDFB2, &f) == 0 && f.fb_id, "ADDFB2");
        handles[i] = cd.handle;
        fbs[i] = f.fb_id;
        pitches[i] = cd.pitch;
    }
    (void)pitches;

    /* Another opener isn't master. */
    int other = open("/dev/dri/card0", O_RDWR);
    struct drm_mode_crtc sc = {.set_connectors_ptr = (uintptr_t)&conn, .count_connectors = 1, .crtc_id = crtc,
                               .fb_id = fbs[0], .mode_valid = 1, .mode = mode};
    check(ioctl(other, DRM_IOCTL_MODE_SETCRTC, &sc) < 0 && errno == EACCES, "SETCRTC from a non-master: EACCES");
    check(ioctl(other, DRM_IOCTL_SET_MASTER, 0) < 0, "SET_MASTER while another is master");
    close(other);

    check(ioctl(fd, DRM_IOCTL_MODE_SETCRTC, &sc) == 0, "SETCRTC");
    struct drm_mode_crtc gcr = {.crtc_id = crtc};
    check(ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &gcr) == 0 && gcr.fb_id == fbs[0] && gcr.mode_valid, "GETCRTC: it's shown");
    int fb0 = open("/dev/fb0", O_RDONLY);
    uint32_t px = 0;
    check(fb0 >= 0 && pread(fb0, &px, 4, (h / 2 * w + w / 2) * 4) == 4, "read /dev/fb0");
    check(direct || (px & 0xffffff) == 0x336699, "the screen shows it (copied: no virtio GPU)");
    check(!direct || (px & 0xffffff) != 0x336699, "with a virtio GPU it's shown directly, not copied");

    struct pollfd p = {fd, POLLIN, 0};
    check(poll(&p, 1, 0) == 0, "no events yet");
    double t0 = now();
    int flips = 6;
    for (int i = 1; i <= flips; i++) {
        struct drm_mode_crtc_page_flip pf = {.crtc_id = crtc, .fb_id = fbs[i % 2], .flags = 1, .user_data = 1000 + i};
        check(ioctl(fd, DRM_IOCTL_MODE_PAGE_FLIP, &pf) == 0, "PAGE_FLIP");
        check(poll(&p, 1, 1000) == 1 && (p.revents & POLLIN), "poll: the flip's event");
        struct drm_event_vblank e;
        check(read(fd, &e, sizeof e) == sizeof e && e.type == 2 && e.user_data == (uint64_t)(1000 + i) && e.crtc_id == crtc,
              "read the flip's event");
    }
    double took = now() - t0;
    check(took > 0.07 && took < 1.0, "flips paced to about 60 a second");
    check(pread(fb0, &px, 4, (h / 2 * w + w / 2) * 4) == 4 && (direct || (px & 0xffffff) == 0x336699), "the last flip shows fb 0 again");

    union drm_wait_vblank wv = {.request = {.type = 1 /* relative */, .sequence = 0}};
    check(ioctl(fd, DRM_IOCTL_WAIT_VBLANK, &wv) == 0 && wv.reply.sequence >= (uint32_t)flips, "WAIT_VBLANK");

    /* 7. Universal planes, and the cursor. */
    uint32_t planes[4] = {0};
    struct drm_mode_get_plane_res pr = {0};
    check(ioctl(fd, DRM_IOCTL_MODE_GETPLANERESOURCES, &pr) == 0 && pr.count_planes == 0, "no planes without universal planes");
    struct drm_set_client_cap up = {.capability = 2, .value = 1};
    check(ioctl(fd, DRM_IOCTL_SET_CLIENT_CAP, &up) == 0, "DRM_CLIENT_CAP_UNIVERSAL_PLANES");
    pr.plane_id_ptr = (uintptr_t)planes;
    pr.count_planes = 4;
    check(ioctl(fd, DRM_IOCTL_MODE_GETPLANERESOURCES, &pr) == 0 && (pr.count_planes == 1 || pr.count_planes == 2),
          "the primary plane (and the cursor's)");
    for (uint32_t i = 0; i < pr.count_planes && i < 4; i++) {
        uint32_t prop = 0;
        uint64_t value = 9;
        struct drm_mode_obj_get_properties op = {.props_ptr = (uintptr_t)&prop, .prop_values_ptr = (uintptr_t)&value,
                                                 .count_props = 1, .obj_id = planes[i], .obj_type = 0xeeeeeeee};
        check(ioctl(fd, DRM_IOCTL_MODE_OBJ_GETPROPERTIES, &op) == 0 && op.count_props == 1 && value == (i == 0 ? 1 : 2),
              "each plane's type: Primary, Cursor");
    }
    if (pr.count_planes == 2) {
        struct drm_mode_create_dumb cb = {.width = 64, .height = 64, .bpp = 32};
        check(ioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &cb) == 0 && cb.pitch == 256, "a 64x64 cursor buffer");
        struct drm_mode_map_dumb cm = {.handle = cb.handle};
        ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &cm);
        uint32_t *img = mmap(NULL, cb.size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, cm.offset);
        if (img != MAP_FAILED)
            for (int i = 0; i < 64 * 64; i++)
                img[i] = 0xff00ff00;
        struct drm_mode_cursor cur = {.flags = 1 | 2, .crtc_id = crtc, .x = 100, .y = 80, .width = 64, .height = 64, .handle = cb.handle};
        check(ioctl(fd, DRM_IOCTL_MODE_CURSOR, &cur) == 0, "CURSOR: shown from the dumb buffer");
        struct drm_mode_cursor mv = {.flags = 2, .crtc_id = crtc, .x = 300, .y = 200};
        check(ioctl(fd, DRM_IOCTL_MODE_CURSOR, &mv) == 0, "CURSOR: moved");
        struct drm_mode_cursor2 c2 = {.flags = 1, .crtc_id = crtc, .width = 64, .height = 64, .handle = cb.handle, .hot_x = 3, .hot_y = 4};
        check(ioctl(fd, DRM_IOCTL_MODE_CURSOR2, &c2) == 0, "CURSOR2: with a hot spot");
        struct drm_mode_cursor big = {.flags = 1, .crtc_id = crtc, .width = 65, .height = 64, .handle = cb.handle};
        check(ioctl(fd, DRM_IOCTL_MODE_CURSOR, &big) < 0 && errno == EINVAL, "a cursor bigger than 64x64: EINVAL");
        struct drm_mode_cursor hide = {.flags = 1, .crtc_id = crtc, .handle = 0};
        check(ioctl(fd, DRM_IOCTL_MODE_CURSOR, &hide) == 0, "CURSOR: hidden");
        struct drm_mode_destroy_dumb cd = {.handle = cb.handle};
        ioctl(fd, DRM_IOCTL_MODE_DESTROY_DUMB, &cd);
    }

    struct drm_mode_crtc off = {.crtc_id = crtc};
    check(ioctl(fd, DRM_IOCTL_MODE_SETCRTC, &off) == 0, "SETCRTC with no framebuffer: the console's back");
    check(ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &gcr) == 0 && gcr.fb_id == 0, "GETCRTC: nothing shown");
    for (int i = 0; i < 2; i++) {
        check(ioctl(fd, DRM_IOCTL_MODE_RMFB, &fbs[i]) == 0, "RMFB");
        struct drm_mode_destroy_dumb dd = {.handle = handles[i]};
        check(ioctl(fd, DRM_IOCTL_MODE_DESTROY_DUMB, &dd) == 0, "DESTROY_DUMB");
    }
    check(ioctl(fd, DRM_IOCTL_MODE_RMFB, &fbs[0]) < 0 && errno == ENOENT, "RMFB twice: ENOENT");
    check(ioctl(fd, DRM_IOCTL_DROP_MASTER, 0) == 0, "DROP_MASTER");
    close(fb0);
    close(fd);

    if (failures) {
        printf("%d checks failed\n", failures);
        return 1;
    }
    printf("all checks passed\n");
    return 0;
}
