//! Dense LU with partial pivoting, for real and complex numbers. The circuits here have tens of
//! unknowns, where dense beats sparse.
use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct C64 {
    pub re: f64,
    pub im: f64,
}
pub fn c(re: f64, im: f64) -> C64 {
    C64 { re, im }
}
impl C64 {
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
}
impl Add for C64 {
    type Output = C64;
    fn add(self, o: C64) -> C64 {
        c(self.re + o.re, self.im + o.im)
    }
}
impl Sub for C64 {
    type Output = C64;
    fn sub(self, o: C64) -> C64 {
        c(self.re - o.re, self.im - o.im)
    }
}
impl Mul for C64 {
    type Output = C64;
    fn mul(self, o: C64) -> C64 {
        c(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}
impl Div for C64 {
    type Output = C64;
    fn div(self, o: C64) -> C64 {
        let d = o.re * o.re + o.im * o.im;
        c((self.re * o.re + self.im * o.im) / d, (self.im * o.re - self.re * o.im) / d)
    }
}
impl Neg for C64 {
    type Output = C64;
    fn neg(self) -> C64 {
        c(-self.re, -self.im)
    }
}

pub trait Num:
    Copy + Default + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self>
{
    fn mag(self) -> f64;
}
impl Num for f64 {
    fn mag(self) -> f64 {
        self.abs()
    }
}
impl Num for C64 {
    fn mag(self) -> f64 {
        self.re.abs() + self.im.abs()
    }
}

/// Square matrix, row by row.
#[derive(Clone, Debug)]
pub struct Mat<T> {
    pub n: usize,
    pub a: Vec<T>,
}
impl<T: Num> Mat<T> {
    pub fn zeros(n: usize) -> Self {
        Mat { n, a: vec![T::default(); n * n] }
    }
    #[inline]
    pub fn at(&self, i: usize, j: usize) -> T {
        self.a[i * self.n + j]
    }
    #[inline]
    pub fn add(&mut self, i: usize, j: usize, v: T) {
        let k = i * self.n + j;
        self.a[k] = self.a[k] + v;
    }
    #[inline]
    pub fn set(&mut self, i: usize, j: usize, v: T) {
        self.a[i * self.n + j] = v;
    }

    /// Solves A x = b in place (A is destroyed, b becomes x). Rows are scaled for pivoting.
    /// On failure, returns the unknown that could not be determined.
    pub fn solve(&mut self, b: &mut [T]) -> Result<(), usize> {
        let n = self.n;
        let mut scale = vec![0.0f64; n];
        for i in 0..n {
            scale[i] = self.a[i * n..(i + 1) * n].iter().fold(0.0, |m, v| f64::max(m, v.mag()));
            if !(scale[i] > 0.0) || !scale[i].is_finite() {
                return Err(i);
            }
        }
        for k in 0..n {
            let (mut p, mut best) = (k, -1.0);
            for i in k..n {
                let m = self.at(i, k).mag() / scale[i];
                if m > best {
                    best = m;
                    p = i;
                }
            }
            if !(best > 1e-18) {
                return Err(k);
            }
            if p != k {
                for j in 0..n {
                    self.a.swap(k * n + j, p * n + j);
                }
                b.swap(k, p);
                scale.swap(k, p);
            }
            let (top, bot) = self.a.split_at_mut((k + 1) * n);
            let pr = &top[k * n..];
            let piv = pr[k];
            for i in 0..(n - k - 1) {
                let row = &mut bot[i * n..(i + 1) * n];
                if row[k].mag() == 0.0 {
                    continue;
                }
                let m = row[k] / piv;
                for (r, p) in row[k + 1..].iter_mut().zip(&pr[k + 1..]) {
                    *r = *r - m * *p;
                }
                b[k + 1 + i] = b[k + 1 + i] - m * b[k];
            }
        }
        for i in (0..n).rev() {
            let mut s = b[i];
            for j in i + 1..n {
                s = s - self.at(i, j) * b[j];
            }
            b[i] = s / self.at(i, i);
        }
        Ok(())
    }
}
