# 20 MHz crystal Colpitts: output swing against emitter resistance

**Status:** prediction, December 27, 2026. Bench measurements are still to come.

## Findings

- With the present 2.2 kΩ emitter resistor, the scope should show about **3.2 V p-p** at the
  emitter, from 1.4 to 4.7 V, with a kink on the rising side near 3.4 V.
- 2.2 kΩ sits at a bend in the curve. Below about 2 kΩ the 5 V supply limits the swing. Above it,
  the emitter current does, and the swing falls quickly.
- **The crystal is driven hard:** about 1.1 mW at 2.2 kΩ. Many small crystals are rated for
  100 to 200 µW. A 10 kΩ resistor cuts it to about 40 µW and still starts with a 5x margin, for
  0.6 V p-p.
- Oscillation stops near 52 kΩ.
- A 10x probe changes the circuit. Without one, the swing at 2.2 kΩ would be 4.0 V p-p.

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

## How far to trust it

**The arithmetic is checked.** ngspice, run as a long transient on the same circuit, agrees within 0.2%:

| Emitter resistor | Kestrel | ngspice |
|---|---|---|
| 1 kΩ | 4.217 V p-p | 4.210 V p-p |
| 1.5 kΩ | 3.795 V p-p | 3.789 V p-p |
| 4.7 kΩ | 1.391 V p-p | 1.390 V p-p |
| 15 kΩ | 0.3763 V p-p | 0.3762 V p-p |

Both use the same transistor model, so this says nothing about whether the model fits the real parts.

**The bench comparison is informal so far.** The scope trace looked close to the prediction, kink
included, but only from memory. The 30 Ω ESR was chosen to fit that trace, so the match at 2.2 kΩ
isn't independent evidence. The rest of the curve will be.

**The curve can't separate ESR from stray capacitance.** A 22 Ω crystal with 4 pF of stray at the
base gives the same curve as 30 Ω with none, within 2%. A NanoVNA sweep of the crystal can tell
them apart.

## Next

1. Put a pot in place of the emitter resistor, with a fixed 1.5 kΩ in series on the emitter side.
   Measure the total resistance with the power off, and fill in the table.
2. Save a scope trace at 2.2 kΩ as CSV.
3. Sweep the crystal with the NanoVNA and fit it with `kestrel xtal --fit`.

## Reproduce

From this folder, with Kestrel built or in `bin`:

    ..\..\bin\kestrel osc circuit.cir --at Y1 --probe e
    ..\..\bin\kestrel sweep circuit.cir --at Y1 --probe e --vary RE=1.5k,2.2k,3.3k,4.7k,6.8k,10k,15k
    ..\..\bin\kestrel sweep circuit.cir --at Y1 --probe e --vary Y1.ESR=20,30,40 --vary RE=2.2k,4.7k,10k
