# Kestrel

Circuit studies: describe a circuit and a question, and get an answer with its evidence. This is
the first piece, the solver: a Rust program run from the command line, with no dependencies.

    kestrel osc examples/Colpitts-20MHz.cir --at Y1

It reads ordinary SPICE netlists and .model lines. `kestrel --help` lists every command.

| Command | Answers |
|---|---|
| `op`, `ac`, `tran` | bias, frequency response, response in time |
| `osc` | does it start, with what margin, and where does it settle: frequency, swing, drive level |
| `sweep` | the same for a grid of values, or for random parts within tolerance |
| `xtal` | a crystal's datasheet values as L, C and R parts, for any other SPICE |

Add `--json` for programs and agents, and `--csv file` for waveforms.

## Crystals

A crystal is one line, in datasheet terms:

    Y1 b 0 20Meg CL=18p ESR=40 C0=4p Cm=15f

20 MHz is the marked frequency with an 18 pF load. ESR is taken as the motional resistance, which is
the cautious reading. If the datasheet doesn't give Cm, 10f to 20f is typical at 20 MHz.

Time-stepping simulators handle crystals badly for three reasons:

- **Start-up takes thousands of cycles,** and needs a kick or an initial current to begin.
- **The time step shifts the frequency.** The trapezoidal rule reads low by (2 pi / N)^2 / 12 at N
  points per cycle: 1,300 ppm at 50 points. The crystal itself moves by tens of ppm.
- **Lm needs many digits.** Rounding it to three figures can move the frequency by over 1,000 ppm.

`osc` avoids all three. It finds how much extra loss the crystal could carry and still oscillate, first
at small signal (the start margin), then at growing amplitude until none is left (the settled
state). The settled waveform is solved as a Fourier series with the frequency as an unknown.

### Measuring your own with a NanoVNA

1. Connect the crystal in series between the two ports, with short leads.
2. Sweep 19.95 to 20.07 MHz with 401 points for a 20 MHz crystal. That covers both resonances.
   Set the sweep before calibrating.
3. Calibrate, with the through done at the fixture (short where the crystal goes).
4. Save each crystal as its own `.s2p` file, named to match a label on the part.
5. `kestrel xtal --fit folder --mark 20Meg` lists them and prints a `Y` line for each.

**With one port (S11),** connect the crystal from port 1 to ground and save `.s1p`. Calibrate open, short and
load at the crystal's own connections: over so narrow a sweep, uncalibrated cable or board looks exactly
like C0. Sweep 19.98 to 20.05 MHz.

The marked frequency, and so CL, still carries the maker's tolerance. A measured crystal's own
resonance is what the `Y` line reproduces, to within the analyzer's frequency accuracy.

## Models

`2N3904` in a netlist is looked up in the folders in `KESTREL_LIB`, then in `Documents\LTspice` and
LTspice's own library. Those files are read where they are; none are copied here.

## Accuracy

`cargo test --release` checks bias, frequency response and a crystal oscillator against ngspice 41,
and other results against closed-form answers. On the example, with the 2N3904, ngspice at a
0.125 ns step gives 20,000,379 Hz once its known step error is taken out. Kestrel gives the same.

## Not yet

- MOSFETs, JFETs, subcircuits (op-amps), switches, coupled inductors, behavioral sources
- Temperatures other than 27 C, and noise
- Base resistance that varies by IRB
- `osc` assumes one oscillation at the resonator named. It doesn't look for unwanted ones elsewhere.
- Schematics and study documents. Osprey's `.blocks` descriptions and drafting rules are the plan.

## Build

    cargo build --release
