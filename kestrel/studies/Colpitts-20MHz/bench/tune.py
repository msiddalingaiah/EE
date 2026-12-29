"""Tune the unknowns to one trace, then predict the others.

Draws 600 circuits at random within the ranges below, keeps those that give the 3.10 V p-p measured
with transistor B at 2.2k, and runs only those at the other settings. The crystal is as measured
(crystal.s1p), apart from C0, which the sweep could not separate from the cable. Needs numpy.

    python tune.py ../../../bin/kestrel
"""
import json, os, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
import numpy as np

here = os.path.dirname(os.path.abspath(__file__))
kestrel = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else "kestrel"
circuit = os.path.join(here, "..", "circuit-skywire.cir")
u = np.random.default_rng(7).uniform


def draw():
    return {"CP": f"{u(10.5, 12)}p", "Y1.ESR": u(13.8, 14.8), "Y1.Cm": f"{u(10.5, 11.1)}f", "Y1.C0": f"{u(3, 6)}p", "Q1.BF": u(190, 225),
            "Q1.RB": u(15, 140), "Q1.TF": f"{u(300, 750)}p", "CSB": f"{u(1, 4)}p", "CSE": f"{u(1, 4)}p",
            "CSX": f"{u(.2, 1)}p", "C1": f"{u(25.3, 26.8)}p", "C2": f"{u(25.3, 26.8)}p"}


def run(s):
    a = [x for k, v in s.items() for x in ("--set", f"{k}={v}")]
    r = subprocess.run([kestrel, "osc", circuit, "--at", "Y1", "--probe", "e", "--json", "--harmonics", "21"] + a,
                       capture_output=True, text=True)
    o = json.loads(r.stdout) if r.returncode == 0 else {}
    if "nodes" not in o:
        return None
    v = o["nodes"]["V(e)"]
    return v["pp"], v["min"], v["max"], v["average"], o["drive_level"] * 1e6


with ThreadPoolExecutor(os.cpu_count()) as pool:
    tried = [draw() for _ in range(600)]
    first = list(pool.map(run, tried))
    kept = [s for s, r in zip(tried, first) if r and abs(r[0] - 3.10) < .12]
    print(f"kept {len(kept)} of {len(tried)}; base resistance 5/50/95%:", np.percentile([s["Q1.RB"] for s in kept], [5, 50, 95]).round(0))
    print("5% / 50% / 95%      swing V p-p         low V              high V             average V          crystal uW")
    settings = (("B, gain ~205, 2.2k", {}), ("B, gain ~205, 5.1k", {"RE": "5.1k"}),
                ("A, gain ~330, 5.1k", {"RE": "5.1k", "Q1.BF": 330}), ("A, gain ~330, 2.2k", {"Q1.BF": 330}))
    for label, group in (("Before tuning", tried), ("Tuned to the first line", kept)):
        print(label)
        for name, change in settings:
            x = np.array([r for r in pool.map(lambda s: run({**s, **change}), group) if r])
            q = np.percentile(x, [5, 50, 95], axis=0).T
            print(f"{name}  " + "   ".join(" / ".join(f"{v:.0f}" if i == 4 else f"{v:.2f}" for v in r) for i, r in enumerate(q)))
