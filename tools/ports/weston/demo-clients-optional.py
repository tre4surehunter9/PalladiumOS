# Copyright (c) 2026 tre4surehunter9
# Weston's demo clients are all or nothing: one whose library is missing
# (weston-editor needs pangocairo, and so GLib and HarfBuzz) stops the
# build. Here each is left out alone when its libraries aren't there.
# Run in Weston's source directory.
import sys

path = "clients/meson.build"
s = open(path).read()
old_deps = """		foreach depname : t.get('deps', [])
			dep = dependency(depname, required: false)
			if not dep.found()
				error('@0@ requires \\'@1@\\' which was not found. If you rather not build this, set \\'-Ddemo-clients=false\\'.'.format(t_name, depname))
			endif
			t_deps += dep
		endforeach

		executable(
			t_name, t_srcs,
			include_directories: common_inc,
			dependencies: t_deps,
			install: true
		)
"""
new_deps = """		t_ok = true
		foreach depname : t.get('deps', [])
			dep = dependency(depname, required: false)
			if not dep.found()
				message('@0@ left out: it needs \\'@1@\\''.format(t_name, depname))
				t_ok = false
			endif
			t_deps += dep
		endforeach

		if t_ok
			executable(
				t_name, t_srcs,
				include_directories: common_inc,
				dependencies: t_deps,
				install: true
			)
		endif
"""
if s.count(old_deps) != 1:
    sys.exit("demo-clients-optional.py: clients/meson.build isn't as expected")
open(path, "w").write(s.replace(old_deps, new_deps))
