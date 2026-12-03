# Copyright (c) 2026 tre4surehunter9
# Weston's DRM backend puts the pointer on the cursor plane only with its
# GL renderer (GBM makes the cursor's buffers); with pixman it always draws
# the pointer into the picture. Here pixman gets the cursor plane too: its
# two buffers are dumb buffers (as GL's are when GBM is on another device),
# written with memcpy. PalladiumOS's DRM cursor is the virtio GPU's hardware
# cursor: QEMU draws it, as your own pointer, and moving it redraws nothing.
# Run in Weston's source directory.
import sys


def patch(path, pairs):
    s = open(path).read()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f"pixman-cursor.py: {path} isn't as expected:\n{old[:200]}")
        s = s.replace(old, new)
    open(path, "w").write(s)


patch("libweston/backend-drm/state-propose.c", [
    ("""#ifdef BUILD_DRM_GBM
static struct drm_plane_state *
drm_output_prepare_cursor_paint_node(""",
     """#if 1 /* PalladiumOS: with pixman too (dumb cursor buffers) */
static struct drm_plane_state *
drm_output_prepare_cursor_paint_node("""),
    ("""	/* We use GBM to import SHM buffers. */
	assert(b->gbm);
""",
     """	/* (SHM buffers are copied into the cursor's buffer: GBM's, or a dumb
	 * one with pixman.) */
"""),
    # Without GBM every view went to the renderer: the pointer may still go
    # on the cursor plane.
    ("""		if (!b->gbm) {
			drm_debug(b, "\\t\\t\\t\\t[view] not assigning view %p to plane "
			             "(GBM not available)\\n", ev);
			force_renderer = true;
		}""",
     """		if (!b->gbm && ev->layer_link.layer != &b->compositor->cursor_layer) {
			drm_debug(b, "\\t\\t\\t\\t[view] not assigning view %p to plane "
			             "(GBM not available)\\n", ev);
			force_renderer = true;
		}"""),
])

patch("libweston/backend-drm/drm.c", [
    ("""#ifdef BUILD_DRM_GBM
/**
 * Update the image for the current cursor surface""",
     """#if 1 /* PalladiumOS: with pixman too (dumb cursor buffers) */
/**
 * Update the image for the current cursor surface"""),
    ("""	if (bo) {
		if (gbm_bo_write(bo, buf, sizeof buf) < 0)
			weston_log("failed update cursor: %s\\n", strerror(errno));
	} else {
		memcpy(output->gbm_cursor_fb[output->current_cursor]->map,
		       buf, sizeof buf);
	}""",
     """#ifdef BUILD_DRM_GBM
	if (bo) {
		if (gbm_bo_write(bo, buf, sizeof buf) < 0)
			weston_log("failed update cursor: %s\\n", strerror(errno));
	} else
#else
	(void)bo;
#endif
	{
		memcpy(output->gbm_cursor_fb[output->current_cursor]->map,
		       buf, sizeof buf);
	}"""),
    ("""	weston_log("DRM: output %s %s shadow framebuffer.\\n", output->base.name,
		   b->use_pixman_shadow ? "uses" : "does not use");
""",
     """#ifndef BUILD_DRM_GBM
	/* PalladiumOS: the cursor plane's two buffers, dumb ones. */
	if (output->cursor_plane && !device->cursors_are_broken) {
		for (i = 0; i < ARRAY_LENGTH(output->gbm_cursor_fb); i++) {
			output->gbm_cursor_fb[i] =
				drm_fb_create_dumb(device, device->cursor_width,
						   device->cursor_height,
						   DRM_FORMAT_ARGB8888);
			if (!output->gbm_cursor_fb[i]) {
				device->cursors_are_broken = true;
				break;
			}
			output->gbm_cursor_fb[i]->type = BUFFER_CURSOR;
			output->gbm_cursor_handle[i] =
				output->gbm_cursor_fb[i]->handles[0];
		}
	}
#endif

	weston_log("DRM: output %s %s shadow framebuffer.\\n", output->base.name,
		   b->use_pixman_shadow ? "uses" : "does not use");
"""),
    ("""	for (i = 0; i < ARRAY_LENGTH(output->dumb); i++) {
		weston_renderbuffer_unref(output->renderbuffer[i]);
		drm_fb_unref(output->dumb[i]);
		output->dumb[i] = NULL;
		output->renderbuffer[i] = NULL;
	}

	renderer->pixman->output_destroy(&output->base);""",
     """	for (i = 0; i < ARRAY_LENGTH(output->dumb); i++) {
		weston_renderbuffer_unref(output->renderbuffer[i]);
		drm_fb_unref(output->dumb[i]);
		output->dumb[i] = NULL;
		output->renderbuffer[i] = NULL;
	}

#ifndef BUILD_DRM_GBM
	/* PalladiumOS: the dumb cursor buffers (freed as dumb buffers). */
	for (i = 0; i < ARRAY_LENGTH(output->gbm_cursor_fb); i++) {
		if (output->gbm_cursor_fb[i]) {
			output->gbm_cursor_fb[i]->type = BUFFER_PIXMAN_DUMB;
			drm_fb_unref(output->gbm_cursor_fb[i]);
			output->gbm_cursor_fb[i] = NULL;
		}
	}
#endif

	renderer->pixman->output_destroy(&output->base);"""),
])
