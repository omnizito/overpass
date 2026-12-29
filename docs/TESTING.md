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
- The short session had two pauses of 0.8-0.9 s.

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
with reduced textures, so real play will use more memory. **The new limits have not been
played yet.**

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
