* Made-up models that use every supported parameter; not real parts.
.model TNPN NPN(IS=2e-14 BF=200 VAF=80 IKF=0.05 ISE=5e-14 NE=1.6 BR=3 VAR=20 RB=60 RBM=20 RC=1 RE=0.2 CJE=10p VJE=0.7 MJE=0.35 CJC=5p VJC=0.6 MJC=0.4 XCJC=0.8 TF=400p XTF=2 VTF=4 ITF=0.05 TR=100n)
.model TPNP PNP(IS=3e-14 BF=120 VAF=60 IKF=0.04 RB=40 RC=2 RE=0.3 CJE=12p CJC=7p TF=600p TR=80n)
.model TD D(IS=3e-9 N=1.8 RS=0.6 CJO=4p VJ=0.7 M=0.4 TT=8n)
