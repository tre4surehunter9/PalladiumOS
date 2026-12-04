# Sound

[Back to the README](../README.md)

## Sound
PalladiumOS plays sound through a virtio sound card (QEMU's `-device virtio-sound-pci`, which `cargo run` adds, played through your computer's sound system) or an AC'97 one (Intel's ICH audio, QEMU's `-device AC97`; `PALLADIUM_SOUND=ac97 cargo run`; `PALLADIUM_SOUND=silent` keeps the card but sends its sound nowhere), with the interface Linux programs used before ALSA, OSS:
* `/dev/dsp`: write samples to play them: 8-bit (unsigned or signed), 16-bit or 32-bit (played as its top 16 bits), mono or stereo, 8000 to 48000 Hz (the card plays any rate). The usual ioctls: `SNDCTL_DSP_SPEED`, `SETFMT`, `CHANNELS`, `SETFRAGMENT` (how much is buffered: latency), `GETOSPACE`, `GETODELAY`, `GETOPTR`, `SYNC`, `RESET`, `NONBLOCK`... A write waits while the card's buffers are full (or says `EAGAIN`, non-blocking), and `poll` says when there's room. One program at a time.
* `/dev/mixer`: the master and PCM volumes (`SOUND_MIXER_READ_VOLUME`, `WRITE_VOLUME`, `PCM`...).
* `/proc/sound`: the card and what it's playing.
* `play song.wav` plays WAV files (uncompressed 8- or 16-bit), `play -t 440 1` a tone; `volume` shows the volume and `volume 70` sets it.
* `mpg123 song.mp3` plays MP3s (and MP1/MP2; `mpg123 -Z *.mp3` shuffles, `-v` shows the progress); `out123` plays raw sound or makes tones (`out123 --wave-freq 440 --timelimit 44100`).
* `ogg123 song.ogg` plays Ogg Vorbis files; `oggenc song.wav` and `oggdec song.ogg` convert to and from WAV; `ogginfo` and `vorbiscomment` show and edit their details.
* `sox` (sox_ng) converts and changes sound files (`sox in.wav out.ogg rate 22050 vol 0.5`; WAV, AIFF, AU, raw, Ogg Vorbis...; effects like `reverb`, `trim`, `fade`, `speed`, `synth`), plays them on the card with `-d` (`sox song.ogg -d`, `sox -n -d synth 1 sine 440`), and `soxi` shows a file's details. (PalladiumOS's `play` stays `play`.)
* DOOM (Freedoom) has its sound effects and music.

The kernel's timer ticks 1000 times a second (1 ms), so a program waiting for room in the card's buffers is woken in time. Not yet: recording, Intel HD Audio (the sound hardware of PCs since 2004), ALSA (`/dev/snd`, which most programs in Alpine use).
