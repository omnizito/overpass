# Tests and measurements

Everything here comes from **one PC**: Core i5-13500H, 16 GB of RAM, GeForce RTX 4060 Laptop
(8 GB), CachyOS, NVIDIA open kernel module 620.85.02 and NVK. Expect other results elsewhere.

## Real sessions

Both used 1080p, DLSS Quality, DLSS frame generation at 2x and ray tracing off, on PengVIn `8462b442`.

| | 29 December, long | 29 December, short |
| --- | --- | --- |
| Length | 68 min | 26 min |
| Frame generation | DLSS Lite | DLSS Full |
| Base FPS, median | 33.5 | 34.8 |
| Shown FPS, median | 65.0 | 60.5 |
| GPU errors | none | none |

The two sessions covered different places, so they do not compare Lite with Full.

- In heavy scenes of the short session the GPU was the limit, 91-99% busy. Frame rate
  followed the number of draw calls, not the CPU clock, even with the CPU at 90-100 °C.
- At the end of the long session base FPS fell to 10-16 for its last minutes. The cause is unknown.
- The short session had two pauses of 0.8-0.9 s, explained below.

## Benchmark

`./vi benchmark` drives the same 150 s route each time, from a copy of the same save. These
runs used 1080p, 2x frame generation and ray tracing at its minimum. Each row changes only
what it names.

| Settings | Runs | Real FPS, median | 1% low | Shown FPS, median |
| --- | --- | --- | --- | --- |
| DLSS Quality, Full | 3 | 29.7, 30.4, 29.8 | 11.7, 14.4, 15.0 | 57, 61, 59 |
| DLSS Quality, **Lite** | 2 | 32.1, 31.4 | 15.3, 15.9 | 64, 62 |
| DLSS **Balanced**, Full | 2 | 33.4, 32.9 | 15.5, 15.7 | 65, 67 |
| DLSS **Balanced**, **Lite** | 2 | 34.7, 33.9 | 17.2, 16.3 | 71, 66 |

- Lite gives about 6% more real FPS than Full, Balanced about 11% more than Quality, and
  both together about 14%. Picture quality was not compared.
- Equal runs differ by up to 0.8 FPS, so smaller differences mean nothing here.
- None of these runs lost the GPU. They are too short to say anything about the hang below.

## Graphics card held at 30 W

In some runs, the graphics card's power limit falls from 90 W to 30 W and stays there, for a
minute or for the whole run. Its clock then falls from 2535 to about 1700 MHz. With equal
settings, a run held at 30 W almost throughout had a median of 21 real FPS, and one without it
28.

The cause is unknown. These did **not** prevent it: limiting the CPU to 45 W, asking for the
performance profile before the game starts, and stopping `nvidia-powerd`. Once, while the card
was held, switching the power profile and restarting `nvidia-powerd` did not release it. Owners
of other Lenovo laptops report similar limits, so the laptop's firmware is a suspect. The sensor
log shows it in the `gpu_limit_w` column.

CPU priority showed no clear change in FPS. Two of its four runs ended early, and one was held
at 30 W.

## Stutter

Pauses came from **shaders compiled during play**. In the short session, the pauses of 881 and
804 ms match shaders that took 889 and 840 ms to compile. In the first benchmark, two shaders were
compiled on the way and the longest frame took 609 ms. In the next two equal runs they were
ready, and no frame took more than 100 ms. After preparing all shaders, a run compiled none
on the way, and its longest frame took 112 ms.

**Setup → Prepare shaders → All shaders** compiles them before you play. It has to be repeated
after a driver change.

## The late drop to 10-16 FPS

Still unexplained. The graphics card was only 70% busy during it, so the processor side held
the game back, and it began within a second of closing the map. That session has no sensor
log. New sessions record clock speeds, swap, and how long programs wait for a CPU or for
memory, so that the next one can be explained.

## GPU hangs with DLSS frame generation

On earlier builds, six sessions ended with an NVIDIA Xid 109 error inside a DLSS frame
generation kernel: four with Full and two with Lite. This project turns on PengVIn's
`queues_in_turns` for NVIDIA's kernel driver, which keeps that work from overlapping
graphics. No hang has happened since, but one earlier crash took 52 minutes to appear,
so **this is not a confirmed fix**.

## Adaptive textures

Detail used to drop during loading and never come back. The limits now come from measured
sessions, in which free memory settled at 550-700 MiB. Replaying the memory readings of
three sessions lowers detail for 0 of 26, 13 of 69 and 11 of 52 minutes. Those sessions ran
with reduced textures, so real play uses more memory. In the benchmark runs above, full
detail stayed on, with about 600 MiB free and never less than about 390. A long session with
the new limits has not been played yet.

## Automatic tests

`./test.sh` runs the texture controller tests, the tests of the app and the updater,
and binds your game files with both presets without starting the game. `./test.sh --full`
adds a Vulkan memory test and PengVIn's own texture tests.

The updater is tested on a small stand-in project: failed builds, failed checks, power cuts
in the middle of a change, going back and moving forward again. On the real PC it has
updated the separately installed PengVIn once. Overpass itself has not yet had a newer
release to install, and **Go back** has not been used outside the tests.

The window is tested without a screen: the tests click, type and read it at its normal and its
smallest size.

`cargo test` runs the tests of the app and the updater alone.
