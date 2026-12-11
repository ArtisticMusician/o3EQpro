# o3EQpro

Zero-dependency, real-time safe 32-band parametric equalizer built on `o3crust` and `o3dsp`.

## Features

- 32-band parametric EQ with per-instance active band count (`2 / 4 / 8 / 16 / 32`)
- Real-time log-spaced spectrum analyzer, analytic EQ curve, and stereo peak/RMS meters
- Same-process peer instance overlay and collision display (hosts that sandbox each plugin instance in its own process will show no peers)

## Build and bundle

```sh
cargo build --release
bash tools/bundle.sh
```

This produces two loadable plugin artifacts under `target/release/bundles/`:

- **VST3 bundle:** `target/release/bundles/o3EQpro.vst3/Contents/x86_64-win/o3EQpro.vst3`
- **CLAP plugin:** `target/release/bundles/o3EQpro.clap`

## Windows host scan folders

- **VST3:** `%COMMONPROGRAMFILES%\VST3` (copy the `o3EQpro.vst3` folder there)
- **CLAP:** `%COMMONPROGRAMFILES%\CLAP` (or the CLAP folder configured in your host)

## Manual host verification

1. Load `o3EQpro` on an audio track in your DAW.
2. Play audio and confirm the spectrum, EQ curve, and L/R meters draw smoothly.
3. Drag a band handle and confirm the parameter automation and EQ response update cleanly.
4. Compare CPU usage with `2` active bands versus `32` active bands.
