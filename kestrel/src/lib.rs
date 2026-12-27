//! Kestrel's solver. Every analysis works on one form of the circuit equations:
//!     f(x) + d/dt q(x) + s(t) = 0
//! where x holds node voltages and branch currents.
pub mod ac;
pub mod circuit;
pub mod devices;
pub mod fit;
pub mod linalg;
pub mod netlist;
pub mod op;
pub mod osc;
pub mod sweep;
pub mod tran;
pub mod xtal;

pub type Res<T> = Result<T, String>;
