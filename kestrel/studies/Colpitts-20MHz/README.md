# 20 MHz crystal Colpitts: what sets the output swing

**Status:** predicted December 27, 2026; checked on December 29 against a skywire build and a measured
crystal.

## Findings

- **On the bench, Kestrel predicts the swing within about 3%,** with the crystal measured and the rest tuned to
  one trace. The other three traces cover two transistors and two emitter resistors. See
  [Bench results](#bench-results-skywire-build).
- **The crystal's ESR is 14.3 Ω.** Before it was measured, the scope traces alone had pointed to 12 to 24 Ω.
- **It reads the average level high,** by 0.05 to 0.3 V, more at larger swings. The cause isn't known.
- As first predicted, with a 30 Ω crystal: at 2.2 kΩ, the scope should show about **3.2 V p-p** at the
  emitter, from 1.4 to 4.7 V, with a kink on the rising side near 3.4 V.
- 2.2 kΩ sits at a bend in the curve. Below about 2 kΩ the 5 V supply limits the swing. Above it,
  the emitter current does, and the swing falls quickly.
- **The crystal is driven hard:** about 1.1 mW at 2.2 kΩ. Many small crystals are rated for
  100 to 200 µW. A 10 kΩ resistor cuts it to about 40 µW and still starts with a 5x margin, for
  0.6 V p-p.
- Oscillation stops near 52 kΩ.
- A 10x probe changes the circuit. Without one, the swing at 2.2 kΩ would be 4.0 V p-p.
- **Without R2,** the swing is lower below about 4 kΩ and higher above it. It depends less on the
  crystal and more on the transistor's gain.
- **With a current mirror** in place of the resistor, the swing is nearly proportional to emitter
  current: about 2.4 V p-p per mA for a 30 Ω crystal, up to about 1.2 mA.

## Circuit

![Schematic of the oscillator](schematic.png)

The simulated circuit is [circuit.cir](circuit.cir). The drawing, [schematic.osprey](schematic.osprey),
passes Osprey's drafting and electrical checks.

| Assumed | Value | Basis |
|---|---|---|
| Supply, C1, C2 | 5 V, 27 pF, 27 pF | to be confirmed against the board |
| Probe | 10 MΩ and 10 pF | estimate |
| Crystal ESR | 30 Ω | guessed from the swing on the scope |
| Crystal C0, Cm, CL | 4 pF, 15 fF, 18 pF | typical values; the crystals are unmarked |
| 2N3904 | LTspice's library model | typical part |
| Stray capacitance | none | unknown |

## Bench results: skywire build

Built over copper-clad board with short wires, sockets for the crystal and transistor, 15 nF from the
collector to the copper, C1 and C2 of 27 pF (about 26 pF measured), and a P6106A probe with a spring
clip on a Siglent SDS1202X-E. The simulated circuit is [circuit-skywire.cir](circuit-skywire.cir).

![Measured and simulated emitter waveforms for two transistors and two emitter resistors](skywire.png)

The plot uses that one circuit file for all four traces. Its crystal is as measured, and one value, the
transistor's extra base resistance (RBX), is tuned to the first trace. The table uses
[bench/tune.py](bench/tune.py), which allows for everything still unknown: of 600 random circuits, it keeps
the 78 that match the first trace, and runs those at the other settings. Ranges cover 90% of the circuits.

| Transistor, emitter resistor | Swing, nothing tuned | Swing, tuned to the first trace | Measured swing | Tuned average | Measured average |
|---|---|---|---|---|---|
| B, 2.2 kΩ | 2.79 to 3.63 V p-p | *tuned here* | 3.10 V p-p | 2.90 V | 2.61 V |
| B, 5.1 kΩ | 1.06 to 1.86 V p-p | 1.15 V p-p (1.10 to 1.21) | 1.16 V p-p | 2.24 V | 2.16 V |
| A, 5.1 kΩ | 1.09 to 1.91 V p-p | 1.18 V p-p (1.13 to 1.24) | 1.17 V p-p | 2.29 V | 2.24 V |
| A, 2.2 kΩ | 2.98 to 3.57 V p-p | 3.22 V p-p (3.16 to 3.28) | 3.17 V p-p | 3.06 V | 2.81 V |

These figures were run after the traces, once the crystal was measured. Predictions made earlier, with its ESR
still unknown, came within 4%. The one made before its trace was taken said about 3.2 V p-p for the last row.
The scope's own accuracy is about 3%.

Bias, with the crystal out:

| Transistor, emitter resistor | Measured base, emitter | Kestrel base, emitter | Gain used |
|---|---|---|---|
| B, 2.2 kΩ | 2.32, 1.683 V | 2.320, 1.672 V | 205 |
| B, 5.1 kΩ | 2.43, 1.82 V | 2.417, 1.789 V | 205 |
| A, 5.1 kΩ | 2.47, 1.876 V | 2.447, 1.820 V | 330 |
| A, 2.2 kΩ | 2.38, 1.783 V | 2.384, 1.735 V | 330 |

- **Gain hardly matters to the swing.** The two transistors differ by 1 to 2%.
- **The average is unexplained.** Changing about a dozen model values one at a time didn't account for it.
- **The base resistance looks higher than the library's.** Circuits that match have 85 to 138 Ω; LTspice's
  2N3904 has 20 Ω. This is inferred from the swing, not measured.
- **Which transistor is which** is judged from the bias voltages; the parts aren't marked.

The traces are in [bench/skywire.csv](bench/skywire.csv), already corrected for the 10x probe. The scope's
own files give 1 ns between points at this setting; it is really 0.2 ns.

### The crystal

Measured with a NanoVNA by reflection (S11), 19.95 to 20.05 MHz: [bench/crystal.s1p](bench/crystal.s1p).

| | Measured | First assumed |
|---|---|---|
| ESR | 14.3 Ω (14.1 to 14.6) | 30 Ω |
| Series resonance | 19.9953 MHz | 19.993 MHz |
| Cm | 10.6 to 11.0 fF | 15 fF |
| Q | about 51,000 | 18,000 |

The ranges depend on how the cable is accounted for. About 25 pF of cable and board wasn't calibrated out,
so `kestrel xtal --fit` reports C0 as 29 pF. The crystal's own C0 is still a guess, 3 to 6 pF. 20 MHz
corresponds to a load of about 19 pF.

With this crystal, Kestrel puts the skywire oscillator at 19.9992 MHz with the probe on. That hasn't been
measured yet.

### The breadboard

**The breadboard came first, and misled.** On a solderless breadboard the same circuit gave 3.08 V p-p with
transistor A and 2.83 V with B, 3% and 9% below skywire. The meter read 5 pF and 15 pF too much across C1 and
C2 there, which would have cut the swing far more than that. Those traces aren't used here.

## Waveform at 2.2 kΩ

![Predicted emitter waveform at 1 V and 20 ns per division](waveform.png)

## Swing against emitter resistance

![Predicted swing for emitter resistors from 0.7 to 70 kilohms](swing.png)

| Emitter resistor | Swing, ESR 30 Ω | ESR 40 to 20 Ω | Start margin | Crystal power | Measured |
|---|---|---|---|---|---|
| 1.5 kΩ | 3.80 V p-p | 3.56 to 4.03 V | 13.5x | 1.56 mW | |
| **2.2 kΩ** | **3.25 V p-p** | **2.44 to 3.66 V** | **12.9x** | **1.08 mW** | |
| 3.3 kΩ | 2.07 V p-p | 1.57 to 3.12 V | 11.2x | 459 µW | |
| 4.7 kΩ | 1.39 V p-p | 1.06 to 2.06 V | 9.2x | 213 µW | |
| 6.8 kΩ | 0.92 V p-p | 0.71 to 1.34 V | 7.0x | 96 µW | |
| 10 kΩ | 0.60 V p-p | 0.46 to 0.86 V | 5.1x | 42 µW | |
| 15 kΩ | 0.38 V p-p | 0.28 to 0.55 V | 3.5x | 17 µW | |

Margin and power are for 30 Ω. Start margin is the oscillator's negative resistance divided by the
crystal's ESR; it must be above 1. More points are in [swing.csv](swing.csv).

## Variation: without R2

![Predicted swing with and without R2](swing-no-r2.png)

The base then rests near 4.4 V instead of 2.4 V (at 2.2 kΩ). That roughly doubles the emitter current
for a given resistor, but leaves less headroom: the peaks stop at about 4.9 V over nearly the whole
range. Oscillation continues to about 105 kΩ. Circuit: [circuit-no-r2.cir](circuit-no-r2.cir); data:
[swing-no-r2.csv](swing-no-r2.csv).

| Emitter resistor | Swing with R2 | Swing without R2 | Crystal power without R2 | Measured without R2 |
|---|---|---|---|---|
| 1.5 kΩ | 3.80 V p-p | 2.94 V p-p | 1.33 mW | |
| 2.2 kΩ | 3.25 V p-p | 2.38 V p-p | 893 µW | |
| 3.3 kΩ | 2.07 V p-p | 1.86 V p-p | 552 µW | |
| 4.7 kΩ | 1.39 V p-p | 1.50 V p-p | 352 µW | |
| 6.8 kΩ | 0.92 V p-p | 1.19 V p-p | 217 µW | |
| 10 kΩ | 0.60 V p-p | 0.94 V p-p | 131 µW | |
| 15 kΩ | 0.38 V p-p | 0.74 V p-p | 76 µW | |

- **For a design, keep R2.** For the same 0.9 V p-p it puts less power into the crystal (96 µW at
  6.8 kΩ, against 131 µW at 10 kΩ without it), and the bias depends less on gain. At 4.7 kΩ, a gain
  of 100 instead of 300 changes the swing by -9% with R2 and +21% without.
- **As a test, it's useful.** At 4.7 kΩ, crystals of 20 to 40 Ω give 1.37 to 1.70 V p-p without R2,
  against 1.06 to 2.06 V with it. So this version mostly tests the transistor model.

## Variation: current mirror

![Schematic with a current mirror in place of the emitter resistor](schematic-mirror.png)

RREF and Q2 set the current, and Q3 draws it from the emitter. The simulated circuit is
[circuit-mirror.cir](circuit-mirror.cir); the drawing is [schematic-mirror.osprey](schematic-mirror.osprey).

![Predicted swing against average emitter current, for the mirror and the resistor](swing-mirror.png)

| RREF | Emitter current | Swing | Crystal power | Measured current | Measured swing |
|---|---|---|---|---|---|
| 3.3 kΩ | 1.48 mA | 3.23 V p-p | 1.59 mW | | |
| 4.7 kΩ | 1.01 mA | 2.38 V p-p | 810 µW | | |
| 6.8 kΩ | 0.68 mA | 1.62 V p-p | 374 µW | | |
| 10 kΩ | 0.45 mA | 1.08 V p-p | 165 µW | | |
| 15 kΩ | 0.30 mA | 0.70 V p-p | 69 µW | | |
| 33 kΩ | 0.14 mA | 0.29 V p-p | 12 µW | | |

The current is the average into Q3's collector. More points, and 20 and 40 Ω crystals, are in
[swing-mirror.csv](swing-mirror.csv).

- **The slope measures the crystal:** about 3.2 V/mA at 20 Ω, 2.4 at 30 Ω and 1.9 at 40 Ω. Stray
  capacitance still affects it.
- **The bend near 1.4 mA** is where the peaks reach the 5 V supply. Below it, the bottom of the
  waveform hardly moves from 1.75 V, and only the peaks rise.
- **The mirror costs about 15% of the swing** at the same current. Q3's collector-base capacitance adds to
  C2. With it removed in simulation, the mirror gives more swing than the resistor.
- **It can control the amplitude electronically,** as the first step to automatic level control.

## How far to trust it

**The arithmetic is checked.** ngspice, run as a long transient on the same circuits, agrees within 0.6%:

| Emitter resistor | Kestrel | ngspice |
|---|---|---|
| 1 kΩ | 4.217 V p-p | 4.210 V p-p |
| 1.5 kΩ | 3.795 V p-p | 3.789 V p-p |
| 4.7 kΩ | 1.391 V p-p | 1.390 V p-p |
| 15 kΩ | 0.3763 V p-p | 0.3762 V p-p |
| 2.2 kΩ, without R2 | 2.380 V p-p | 2.371 V p-p |
| 15 kΩ, without R2 | 0.7366 V p-p | 0.7367 V p-p |
| Mirror at 1.50 mA | 3.250 V p-p | 3.248 V p-p |
| Mirror at 0.30 mA | 0.6964 V p-p | 0.6963 V p-p |

The largest difference seen was 0.6%, in the mirror at 2.3 mA.

Both use the same transistor model, so this says nothing about whether the model fits the real parts.

**The bench check covers little ground so far:** one crystal, one build, two transistors and two resistors.
The version without R2 and the current mirror haven't been built.

**The curve can't separate ESR from stray capacitance.** A 22 Ω crystal with 4 pF of stray at the
base gives the same curve as 30 Ω with none, within 2%. The NanoVNA sweep settled the ESR.

## Next

1. Measure the running frequency. Expect about 19.9992 MHz at 2.2 kΩ.
2. Lift one end of R2 and repeat the same settings. Expect less swing at 2.2 kΩ and more at 10 kΩ.
3. Build the mirror with 3.9 kΩ in series with a 100 kΩ pot for RREF. To measure the current, put 100 Ω
   in both mirror emitters and read the DC voltage across Q3's: 100 mV is 1 mA. In simulation this
   lowers the current by 3 to 14%, so plot against the measured current.
4. Find out why the average reads high.

## Reproduce

From this folder, with Kestrel built or in `bin`:

    ..\..\bin\kestrel osc circuit.cir --at Y1 --probe e
    ..\..\bin\kestrel sweep circuit.cir --at Y1 --probe e --vary RE=1.5k,2.2k,3.3k,4.7k,6.8k,10k,15k
    ..\..\bin\kestrel sweep circuit.cir --at Y1 --probe e --vary Y1.ESR=20,30,40 --vary RE=2.2k,4.7k,10k
    ..\..\bin\kestrel sweep circuit-no-r2.cir --at Y1 --probe e --vary RE=1.5k,2.2k,3.3k,4.7k,6.8k,10k,15k
    ..\..\bin\kestrel osc circuit-skywire.cir --at Y1 --probe e --set RE=5.1k --set Q1.BF=205
    python bench\tune.py ..\..\bin\kestrel
    ..\..\bin\kestrel xtal --fit bench\crystal.s1p --mark 20Meg
    ..\..\bin\kestrel osc circuit-mirror.cir --at Y1 --probe "e,I(VM)" --set RREF=5.6k

For the mirror, the average of I(VM) is the emitter current.
