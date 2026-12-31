use std::cmp::Ordering;

use rust_decimal::Decimal;

/// Maximum mantissa supported by `rust_decimal::Decimal` (`2^96 - 1`).
const MAX_DECIMAL_MANTISSA: u128 = 79_228_162_514_264_337_593_543_950_335;

/// Maximum base-10 fractional scale supported by `rust_decimal::Decimal`.
const MAX_DECIMAL_SCALE: u32 = 28;

/// Minimal pure-Rust arbitrary-precision unsigned integer (little-endian base `2^32`).
///
/// Invariant: no trailing zero limbs (`limbs.last() != Some(&0)`), with `0`
/// represented by an empty vector. All internal arithmetic uses checked
/// operations and returns `None` rather than clamping, saturating, or panicking.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BigUint {
    limbs: Vec<u32>,
}

impl BigUint {
    fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    fn one() -> Self {
        Self { limbs: vec![1] }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    fn from_u128(mut value: u128) -> Self {
        let mut limbs = Vec::new();
        while value != 0 {
            limbs.push((value & 0xFFFF_FFFF) as u32);
            value >>= 32;
        }
        Self { limbs }
    }

    fn to_u128(&self) -> Option<u128> {
        if self.limbs.len() > 4 {
            return None;
        }
        let mut acc = 0_u128;
        for &limb in self.limbs.iter().rev() {
            acc = acc.checked_shl(32)? | u128::from(limb);
        }
        Some(acc)
    }

    fn bit_len(&self) -> Option<usize> {
        match self.limbs.last() {
            None => Some(0),
            Some(&top) => {
                let full_words = self.limbs.len().checked_sub(1)?.checked_mul(32)?;
                let top_bits = 32_usize.checked_sub(top.leading_zeros() as usize)?;
                full_words.checked_add(top_bits)
            }
        }
    }

    fn bit(&self, idx: usize) -> bool {
        let limb_idx = idx / 32;
        let bit_idx = idx % 32;
        self.limbs
            .get(limb_idx)
            .is_some_and(|&limb| ((limb >> bit_idx) & 1) != 0)
    }

    fn set_bit(&mut self, idx: usize) -> Option<()> {
        let limb_idx = idx / 32;
        let bit_idx = idx % 32;
        let needed_len = limb_idx.checked_add(1)?;
        if self.limbs.len() < needed_len {
            self.limbs.resize(needed_len, 0);
        }
        self.limbs[limb_idx] |= 1_u32 << bit_idx;
        Some(())
    }

    fn trailing_zeros(&self) -> Option<usize> {
        for (i, &limb) in self.limbs.iter().enumerate() {
            if limb != 0 {
                return i
                    .checked_mul(32)?
                    .checked_add(limb.trailing_zeros() as usize);
            }
        }
        Some(0)
    }

    fn shl_assign_one(&mut self) {
        let mut carry = 0_u32;
        for limb in &mut self.limbs {
            let next_carry = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = next_carry;
        }
        if carry != 0 {
            self.limbs.push(carry);
        }
    }

    fn shl_assign(&mut self, bits: usize) {
        if self.is_zero() || bits == 0 {
            return;
        }
        let word_shift = bits / 32;
        let bit_shift = bits % 32;
        if bit_shift > 0 {
            let mut carry = 0_u32;
            let carry_shift = 32 - bit_shift;
            for limb in &mut self.limbs {
                let next_carry = *limb >> carry_shift;
                *limb = (*limb << bit_shift) | carry;
                carry = next_carry;
            }
            if carry != 0 {
                self.limbs.push(carry);
            }
        }
        if word_shift > 0 {
            let mut shifted = vec![0_u32; word_shift];
            shifted.extend_from_slice(&self.limbs);
            self.limbs = shifted;
        }
    }

    fn shr_assign(&mut self, bits: usize) {
        if self.is_zero() || bits == 0 {
            return;
        }
        let word_shift = bits / 32;
        if word_shift >= self.limbs.len() {
            self.limbs.clear();
            return;
        }
        let bit_shift = bits % 32;
        self.limbs.drain(0..word_shift);
        if bit_shift > 0 {
            let mut carry = 0_u32;
            let carry_shift = 32 - bit_shift;
            for limb in self.limbs.iter_mut().rev() {
                let next_carry = *limb << carry_shift;
                *limb = (*limb >> bit_shift) | carry;
                carry = next_carry;
            }
        }
        self.trim();
    }

    fn checked_add(&self, rhs: &Self) -> Option<Self> {
        let max_len = self.limbs.len().max(rhs.limbs.len());
        let mut out = Vec::with_capacity(max_len.checked_add(1)?);
        let mut carry = 0_u64;
        for i in 0..max_len {
            let a = u64::from(*self.limbs.get(i).unwrap_or(&0));
            let b = u64::from(*rhs.limbs.get(i).unwrap_or(&0));
            let sum = a.checked_add(b)?.checked_add(carry)?;
            out.push((sum & 0xFFFF_FFFF) as u32);
            carry = sum >> 32;
        }
        if carry != 0 {
            out.push(u32::try_from(carry).ok()?);
        }
        let mut result = Self { limbs: out };
        result.trim();
        Some(result)
    }

    fn checked_sub_assign(&mut self, rhs: &Self) -> Option<()> {
        if *self < *rhs {
            return None;
        }
        let mut borrow = 0_i64;
        for i in 0..self.limbs.len() {
            let a = i64::from(self.limbs[i]);
            let b = i64::from(*rhs.limbs.get(i).unwrap_or(&0));
            let mut diff = a.checked_sub(b)?.checked_sub(borrow)?;
            if diff < 0 {
                diff = diff.checked_add(1_i64 << 32)?;
                borrow = 1;
            } else {
                borrow = 0;
            }
            self.limbs[i] = u32::try_from(diff).ok()?;
        }
        if borrow != 0 {
            return None;
        }
        self.trim();
        Some(())
    }

    fn checked_mul_u32(&self, factor: u32) -> Option<Self> {
        if self.is_zero() || factor == 0 {
            return Some(Self::zero());
        }
        let f = u64::from(factor);
        let mut out = Vec::with_capacity(self.limbs.len().checked_add(1)?);
        let mut carry = 0_u64;
        for &limb in &self.limbs {
            let prod = u64::from(limb).checked_mul(f)?.checked_add(carry)?;
            out.push((prod & 0xFFFF_FFFF) as u32);
            carry = prod >> 32;
        }
        if carry != 0 {
            out.push(u32::try_from(carry).ok()?);
        }
        Some(Self { limbs: out })
    }

    fn checked_mul(&self, rhs: &Self) -> Option<Self> {
        if self.is_zero() || rhs.is_zero() {
            return Some(Self::zero());
        }
        if let (Some(a), Some(b)) = (self.to_u128(), rhs.to_u128()) {
            if let Some(prod) = a.checked_mul(b) {
                return Some(Self::from_u128(prod));
            }
        }
        let out_len = self.limbs.len().checked_add(rhs.limbs.len())?;
        let mut out = vec![0_u32; out_len];
        for (i, &a) in self.limbs.iter().enumerate() {
            let a64 = u64::from(a);
            let mut carry = 0_u64;
            for (j, &b) in rhs.limbs.iter().enumerate() {
                let idx = i.checked_add(j)?;
                let prod = a64
                    .checked_mul(u64::from(b))?
                    .checked_add(u64::from(out[idx]))?
                    .checked_add(carry)?;
                out[idx] = (prod & 0xFFFF_FFFF) as u32;
                carry = prod >> 32;
            }
            if carry != 0 {
                let end_idx = i.checked_add(rhs.limbs.len())?;
                out[end_idx] = u32::try_from(carry).ok()?;
            }
        }
        let mut result = Self { limbs: out };
        result.trim();
        Some(result)
    }

    fn checked_div_rem(&self, divisor: &Self) -> Option<(Self, Self)> {
        if divisor.is_zero() {
            return None;
        }
        if self < divisor {
            return Some((Self::zero(), self.clone()));
        }
        if self == divisor {
            return Some((Self::one(), Self::zero()));
        }
        if let (Some(a), Some(b)) = (self.to_u128(), divisor.to_u128()) {
            return Some((
                Self::from_u128(a.checked_div(b)?),
                Self::from_u128(a.checked_rem(b)?),
            ));
        }

        let mut quotient = Self::zero();
        let mut remainder = Self::zero();
        let bits = self.bit_len()?;
        for bit_idx in (0..bits).rev() {
            remainder.shl_assign_one();
            if self.bit(bit_idx) {
                if remainder.limbs.is_empty() {
                    remainder.limbs.push(1);
                } else {
                    remainder.limbs[0] |= 1;
                }
            }
            if remainder >= *divisor {
                remainder.checked_sub_assign(divisor)?;
                quotient.set_bit(bit_idx)?;
            }
        }
        quotient.trim();
        Some((quotient, remainder))
    }

    fn checked_gcd(mut a: Self, mut b: Self) -> Option<Self> {
        if a.is_zero() {
            return Some(b);
        }
        if b.is_zero() {
            return Some(a);
        }
        if let (Some(mut x), Some(mut y)) = (a.to_u128(), b.to_u128()) {
            while y != 0 {
                let r = x.checked_rem(y)?;
                x = y;
                y = r;
            }
            return Some(Self::from_u128(x));
        }

        let a_tz = a.trailing_zeros()?;
        let b_tz = b.trailing_zeros()?;
        let shift = a_tz.min(b_tz);
        a.shr_assign(a_tz);
        loop {
            let tz = b.trailing_zeros()?;
            b.shr_assign(tz);
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            b.checked_sub_assign(&a)?;
            if b.is_zero() {
                break;
            }
        }
        a.shl_assign(shift);
        Some(a)
    }
}

impl Ord for BigUint {
    fn cmp(&self, other: &Self) -> Ordering {
        self.limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }
}

impl PartialOrd for BigUint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Exact non-negative reduced arbitrary-precision rational `num / den`
/// (`den > 0`, `gcd(num, den) == 1`).
///
/// Used internally for running weighted-average entry prices, cumulative
/// quantities, cost/proceeds accumulators, and notional products so
/// intermediate calculations never silently underflow, saturate, or clamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExactRational {
    num: BigUint,
    den: BigUint,
}

impl ExactRational {
    pub(crate) fn zero() -> Self {
        Self {
            num: BigUint::zero(),
            den: BigUint::one(),
        }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.num.is_zero()
    }

    /// Creates an exact non-negative rational from an unsigned 64-bit integer.
    pub(crate) fn from_u64(value: u64) -> Self {
        if value == 0 {
            Self::zero()
        } else {
            Self {
                num: BigUint::from_u128(u128::from(value)),
                den: BigUint::one(),
            }
        }
    }

    /// Converts this non-negative rational to the nearest `u32` using exact
    /// round-half-even on ties, returning `None` if it exceeds `u32::MAX`.
    pub(crate) fn to_rounded_u32(&self) -> Option<u32> {
        if self.is_zero() {
            return Some(0);
        }
        let (q_big, rem) = self.num.checked_div_rem(&self.den)?;
        let q = q_big.to_u128()?;
        let twice_rem = rem.checked_mul_u32(2)?;
        let round_up = match twice_rem.cmp(&self.den) {
            Ordering::Greater => true,
            Ordering::Equal => q % 2 == 1,
            Ordering::Less => false,
        };
        let rounded = if round_up { q.checked_add(1)? } else { q };
        u32::try_from(rounded).ok()
    }

    /// Converts any non-negative [`Decimal`] into its exact reduced rational.
    pub(crate) fn from_non_negative_decimal(value: Decimal) -> Option<Self> {
        if value.is_sign_negative() {
            return None;
        }
        let normalized = value.normalize();
        let mantissa = normalized.mantissa().unsigned_abs();
        if mantissa == 0 {
            return Some(Self::zero());
        }
        let den = 10_u128.checked_pow(normalized.scale())?;
        Self::from_reduced(BigUint::from_u128(mantissa), BigUint::from_u128(den))
    }

    pub(crate) fn checked_add(&self, rhs: &Self) -> Option<Self> {
        if self.is_zero() {
            return Some(rhs.clone());
        }
        if rhs.is_zero() {
            return Some(self.clone());
        }
        let g = BigUint::checked_gcd(self.den.clone(), rhs.den.clone())?;
        let (lhs_den_factor, _) = self.den.checked_div_rem(&g)?;
        let (rhs_den_factor, _) = rhs.den.checked_div_rem(&g)?;
        let lhs_term = self.num.checked_mul(&rhs_den_factor)?;
        let rhs_term = rhs.num.checked_mul(&lhs_den_factor)?;
        let num = lhs_term.checked_add(&rhs_term)?;
        let den = lhs_den_factor.checked_mul(&rhs.den)?;
        Self::from_reduced(num, den)
    }

    /// Subtracts `rhs` from `self`, returning `None` if `self < rhs`.
    pub(crate) fn checked_sub(&self, rhs: &Self) -> Option<Self> {
        if rhs.is_zero() {
            return Some(self.clone());
        }
        let g = BigUint::checked_gcd(self.den.clone(), rhs.den.clone())?;
        let (lhs_den_factor, _) = self.den.checked_div_rem(&g)?;
        let (rhs_den_factor, _) = rhs.den.checked_div_rem(&g)?;
        let mut lhs_scaled = self.num.checked_mul(&rhs_den_factor)?;
        let rhs_scaled = rhs.num.checked_mul(&lhs_den_factor)?;
        lhs_scaled.checked_sub_assign(&rhs_scaled)?;
        let den = lhs_den_factor.checked_mul(&rhs.den)?;
        Self::from_reduced(lhs_scaled, den)
    }

    pub(crate) fn checked_mul(&self, rhs: &Self) -> Option<Self> {
        if self.is_zero() || rhs.is_zero() {
            return Some(Self::zero());
        }
        let g1 = BigUint::checked_gcd(self.num.clone(), rhs.den.clone())?;
        let g2 = BigUint::checked_gcd(rhs.num.clone(), self.den.clone())?;
        let (a_num, _) = self.num.checked_div_rem(&g1)?;
        let (b_den, _) = rhs.den.checked_div_rem(&g1)?;
        let (b_num, _) = rhs.num.checked_div_rem(&g2)?;
        let (a_den, _) = self.den.checked_div_rem(&g2)?;
        Some(Self {
            num: a_num.checked_mul(&b_num)?,
            den: a_den.checked_mul(&b_den)?,
        })
    }

    pub(crate) fn checked_div(&self, rhs: &Self) -> Option<Self> {
        if rhs.is_zero() {
            return None;
        }
        if self.is_zero() {
            return Some(Self::zero());
        }
        let reciprocal = Self {
            num: rhs.den.clone(),
            den: rhs.num.clone(),
        };
        self.checked_mul(&reciprocal)
    }

    /// Computes the exact weighted average `(w1 * self + w2 * other) / (w1 + w2)`
    /// for strictly positive rational weights `w1` and `w2`.
    pub(crate) fn checked_weighted_average(
        &self,
        w1: &Self,
        other: &Self,
        w2: &Self,
    ) -> Option<Self> {
        if w1.is_zero() || w2.is_zero() {
            return None;
        }
        if self == other {
            return Some(self.clone());
        }
        let total_w = w1.checked_add(w2)?;
        let lhs_term = w1.checked_mul(self)?;
        let rhs_term = w2.checked_mul(other)?;
        let numerator = lhs_term.checked_add(&rhs_term)?;
        numerator.checked_div(&total_w)
    }

    /// Converts this rational to a [`Decimal`] **only if** it is exactly
    /// representable with zero remainder, `scale <= 28`, and value `<= Decimal::MAX`.
    ///
    /// Used for quantities so no fractional unit is ever silently rounded away
    /// or truncated at `Decimal::MAX`.
    pub(crate) fn to_exact_decimal(&self) -> Option<Decimal> {
        if self.is_zero() {
            return Some(Decimal::ZERO);
        }

        let (int_part, mut rem) = self.num.checked_div_rem(&self.den)?;
        let mut mantissa = int_part.to_u128()?;
        if mantissa > MAX_DECIMAL_MANTISSA || (mantissa == MAX_DECIMAL_MANTISSA && !rem.is_zero()) {
            return None;
        }

        let mut scale: u32 = 0;
        while !rem.is_zero() {
            if scale >= MAX_DECIMAL_SCALE {
                return None;
            }
            let scaled_rem = rem.checked_mul_u32(10)?;
            let (digit_big, next_rem) = scaled_rem.checked_div_rem(&self.den)?;
            let digit = digit_big.to_u128()?;
            let next_mantissa = mantissa.checked_mul(10)?.checked_add(digit)?;
            if next_mantissa > MAX_DECIMAL_MANTISSA {
                return None;
            }
            mantissa = next_mantissa;
            rem = next_rem;
            scale = scale.checked_add(1)?;
        }

        let mantissa_i128 = i128::try_from(mantissa).ok()?;
        Some(Decimal::from_i128_with_scale(mantissa_i128, scale).normalize())
    }

    /// Converts this rational to the nearest representable [`Decimal`] using
    /// round-half-even on exact ties for values in `[0, Decimal::MAX]`.
    ///
    /// Uses exact arbitrary-precision rational arithmetic (quotient, remainder,
    /// and exact comparison against the midpoint between adjacent representable
    /// `Decimal` values) with no intermediate rounding.
    ///
    /// Any value strictly greater than `Decimal::MAX` (including
    /// `Decimal::MAX + fractional`) returns `None` rather than clamping or
    /// rounding down to `Decimal::MAX`.
    pub(crate) fn to_rounded_decimal(&self) -> Option<Decimal> {
        if self.is_zero() {
            return Some(Decimal::ZERO);
        }

        let max_mantissa_big = BigUint::from_u128(MAX_DECIMAL_MANTISSA);
        let max_scaled_den = self.den.checked_mul(&max_mantissa_big)?;

        // Reject any value strictly greater than Decimal::MAX (scale 0).
        if self.num > max_scaled_den {
            return None;
        }

        // Find the largest scale `s` in `0..=MAX_DECIMAL_SCALE` such that
        // `self <= MAX_DECIMAL_MANTISSA / 10^s`, i.e., `num * 10^s <= MAX_DECIMAL_MANTISSA * den`.
        let mut scale: u32 = 0;
        let mut scaled_num = self.num.clone();
        while scale < MAX_DECIMAL_SCALE {
            let next_scaled_num = scaled_num.checked_mul_u32(10)?;
            if next_scaled_num > max_scaled_den {
                break;
            }
            scaled_num = next_scaled_num;
            scale = scale.checked_add(1)?;
        }

        // Exact integer division at grid scale `scale`:
        //   self * 10^scale = q + rem / den,  0 <= q <= MAX_DECIMAL_MANTISSA,  0 <= rem < den.
        let (q_big, rem) = scaled_num.checked_div_rem(&self.den)?;
        let q = q_big.to_u128()?;

        // Exact representation on grid `scale`.
        if rem.is_zero() {
            let mantissa_i128 = i128::try_from(q).ok()?;
            return Some(Decimal::from_i128_with_scale(mantissa_i128, scale).normalize());
        }

        // Because `rem > 0` and `scaled_num <= MAX_DECIMAL_MANTISSA * den`, we
        // strictly have `q < MAX_DECIMAL_MANTISSA`.
        //
        // Check whether `self` falls inside the scale-transition mantissa boundary
        // gap between the largest representable value at `scale + 1` and the next
        // representable value at `scale`:
        //   L = MAX_DECIMAL_MANTISSA / 10^(scale + 1)
        //   R = (MAX_DECIMAL_MANTISSA / 10 + 1) / 10^scale
        //
        // Since `MAX_DECIMAL_MANTISSA = 2^96 - 1` ends in 5,
        //   L = (BOUNDARY_Q + 1/2) / 10^scale
        //   R = (BOUNDARY_Q + 1) / 10^scale
        // and when `scale < MAX_DECIMAL_SCALE` the loop broke because `self > L`,
        // so `self` lies strictly in `(L, R)` if and only if `q == BOUNDARY_Q`.
        //
        // The exact midpoint of `(L, R)` is `(BOUNDARY_Q + 3/4) / 10^scale`, so
        // comparing `self - L` against `(R - L) / 2` is comparing `4 * rem`
        // against `3 * den`:
        //   - `4 * rem < 3 * den`  => strictly closer to `L` (`MAX_DECIMAL_MANTISSA / 10^(scale + 1)`)
        //   - `4 * rem > 3 * den`  => strictly closer to `R` (`(BOUNDARY_Q + 1) / 10^scale`)
        //   - `4 * rem == 3 * den` => exact tie; `L` ends in 5 (odd) and `R` ends in 4 (even),
        //                             so round-half-even selects `R`.
        const BOUNDARY_Q: u128 = MAX_DECIMAL_MANTISSA / 10;
        if scale < MAX_DECIMAL_SCALE && q == BOUNDARY_Q {
            let four_rem = rem.checked_mul_u32(4)?;
            let three_den = self.den.checked_mul_u32(3)?;
            if four_rem < three_den {
                let mantissa_i128 = i128::try_from(MAX_DECIMAL_MANTISSA).ok()?;
                let next_scale = scale.checked_add(1)?;
                return Some(Decimal::from_i128_with_scale(mantissa_i128, next_scale).normalize());
            }
            let mantissa_i128 = i128::try_from(BOUNDARY_Q.checked_add(1)?).ok()?;
            return Some(Decimal::from_i128_with_scale(mantissa_i128, scale).normalize());
        }

        // Standard grid interval `[q / 10^scale, (q + 1) / 10^scale]`.
        // Compare `rem` against half of `den` via exact `2 * rem` vs `den`,
        // breaking exact ties toward the even mantissa (round-half-even).
        let twice_rem = rem.checked_mul_u32(2)?;
        let round_up = match twice_rem.cmp(&self.den) {
            Ordering::Greater => true,
            Ordering::Equal => q % 2 == 1,
            Ordering::Less => false,
        };
        let rounded_mantissa = if round_up { q.checked_add(1)? } else { q };
        let mantissa_i128 = i128::try_from(rounded_mantissa).ok()?;
        Some(Decimal::from_i128_with_scale(mantissa_i128, scale).normalize())
    }

    fn from_reduced(num: BigUint, den: BigUint) -> Option<Self> {
        if den.is_zero() {
            return None;
        }
        if num.is_zero() {
            return Some(Self::zero());
        }
        let g = BigUint::checked_gcd(num.clone(), den.clone())?;
        let (reduced_num, _) = num.checked_div_rem(&g)?;
        let (reduced_den, _) = den.checked_div_rem(&g)?;
        Some(Self {
            num: reduced_num,
            den: reduced_den,
        })
    }
}

impl Ord for ExactRational {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.den == other.den {
            return self.num.cmp(&other.num);
        }
        let lhs = self
            .num
            .checked_mul(&other.den)
            .expect("BigUint product fits in memory");
        let rhs = other
            .num
            .checked_mul(&self.den)
            .expect("BigUint product fits in memory");
        lhs.cmp(&rhs)
    }
}

impl PartialOrd for ExactRational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Exact signed reduced arbitrary-precision rational `(-1)^negative * magnitude`.
///
/// Used internally for realized gross P&L, realized net P&L, R-multiples, and
/// currency-level signed accumulators so intermediate results never lose
/// precision, saturate, clamp, or produce `-0`.
///
/// Invariant: `negative` is always `false` when `magnitude.is_zero()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SignedRational {
    negative: bool,
    magnitude: ExactRational,
}

impl SignedRational {
    pub(crate) fn zero() -> Self {
        Self {
            negative: false,
            magnitude: ExactRational::zero(),
        }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.magnitude.is_zero()
    }

    pub(crate) fn from_non_negative(magnitude: ExactRational) -> Self {
        Self {
            negative: false,
            magnitude,
        }
    }

    pub(crate) fn from_parts(negative: bool, magnitude: ExactRational) -> Self {
        Self {
            negative: if magnitude.is_zero() { false } else { negative },
            magnitude,
        }
    }

    /// Converts any signed [`Decimal`] into its exact reduced rational.
    pub(crate) fn from_decimal(value: Decimal) -> Option<Self> {
        let negative = value.is_sign_negative();
        let magnitude = ExactRational::from_non_negative_decimal(value.abs())?;
        Some(Self::from_parts(negative, magnitude))
    }

    /// Returns the exact non-negative magnitude `|self|`.
    pub(crate) fn abs_magnitude(&self) -> &ExactRational {
        &self.magnitude
    }

    /// Computes exact `lhs - rhs` as a [`SignedRational`].
    pub(crate) fn diff_non_negative(lhs: &ExactRational, rhs: &ExactRational) -> Option<Self> {
        match lhs.cmp(rhs) {
            Ordering::Equal => Some(Self::zero()),
            Ordering::Greater => Some(Self::from_parts(false, lhs.checked_sub(rhs)?)),
            Ordering::Less => Some(Self::from_parts(true, rhs.checked_sub(lhs)?)),
        }
    }

    pub(crate) fn negate(&self) -> Self {
        Self::from_parts(!self.negative, self.magnitude.clone())
    }

    pub(crate) fn checked_add(&self, rhs: &Self) -> Option<Self> {
        if self.is_zero() {
            return Some(rhs.clone());
        }
        if rhs.is_zero() {
            return Some(self.clone());
        }
        if self.negative == rhs.negative {
            let mag = self.magnitude.checked_add(&rhs.magnitude)?;
            return Some(Self::from_parts(self.negative, mag));
        }
        match self.magnitude.cmp(&rhs.magnitude) {
            Ordering::Equal => Some(Self::zero()),
            Ordering::Greater => {
                let mag = self.magnitude.checked_sub(&rhs.magnitude)?;
                Some(Self::from_parts(self.negative, mag))
            }
            Ordering::Less => {
                let mag = rhs.magnitude.checked_sub(&self.magnitude)?;
                Some(Self::from_parts(rhs.negative, mag))
            }
        }
    }

    pub(crate) fn checked_sub(&self, rhs: &Self) -> Option<Self> {
        self.checked_add(&rhs.negate())
    }

    pub(crate) fn checked_sub_non_negative(&self, rhs: &ExactRational) -> Option<Self> {
        if rhs.is_zero() {
            return Some(self.clone());
        }
        self.checked_sub(&Self::from_non_negative(rhs.clone()))
    }

    pub(crate) fn checked_mul_non_negative(&self, rhs: &ExactRational) -> Option<Self> {
        if self.is_zero() || rhs.is_zero() {
            return Some(Self::zero());
        }
        let mag = self.magnitude.checked_mul(rhs)?;
        Some(Self::from_parts(self.negative, mag))
    }

    pub(crate) fn checked_div_non_negative(&self, rhs: &ExactRational) -> Option<Self> {
        if rhs.is_zero() {
            return None;
        }
        if self.is_zero() {
            return Some(Self::zero());
        }
        let mag = self.magnitude.checked_div(rhs)?;
        Some(Self::from_parts(self.negative, mag))
    }

    /// Converts this signed rational to the nearest representable [`Decimal`]
    /// using round-half-even on exact ties for values in `[Decimal::MIN, Decimal::MAX]`.
    ///
    /// Returns `None` if `|self| > Decimal::MAX` (never saturates or clamps)
    /// and always canonicalizes zero to non-negative `Decimal::ZERO`.
    pub(crate) fn to_rounded_decimal(&self) -> Option<Decimal> {
        let mag_dec = self.magnitude.to_rounded_decimal()?;
        if mag_dec.is_zero() {
            return Some(Decimal::ZERO);
        }
        if self.negative {
            let mut neg = mag_dec;
            neg.set_sign_negative(true);
            Some(neg.normalize())
        } else {
            Some(mag_dec)
        }
    }
}

impl Ord for SignedRational {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => self.magnitude.cmp(&other.magnitude),
            (true, true) => other.magnitude.cmp(&self.magnitude),
        }
    }
}

impl PartialOrd for SignedRational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    fn dec(value: &str) -> Decimal {
        Decimal::from_str(value).expect("valid decimal literal")
    }

    fn rat(value: &str) -> ExactRational {
        ExactRational::from_non_negative_decimal(dec(value)).expect("non-negative decimal")
    }

    #[test]
    fn repeated_small_decimal_weights_stay_exact() {
        let mut avg = rat("100");
        let add_price = rat("100");
        let w = rat("0.001");
        for _ in 0..100 {
            avg = avg
                .checked_weighted_average(&w, &add_price, &w)
                .expect("exact weighted avg");
        }
        assert_eq!(avg.to_rounded_decimal(), Some(dec("100")));
    }

    #[test]
    fn extreme_scale_weighted_average_has_no_overflow_or_cancellation() {
        // Fill 1: qty = 1e-18, price = 1e28  (cost = 1e10)
        // Fill 2: qty = 7000000001, price = 0.0100000000000000000000000001
        // Exact weighted average is ~1.4385714283673469388046647229.
        let p1 = rat("10000000000000000000000000000");
        let q1 = rat("0.000000000000000001");
        let p2 = rat("0.0100000000000000000000000001");
        let q2 = rat("7000000001");

        let avg = p1
            .checked_weighted_average(&q1, &p2, &q2)
            .expect("exact avg");
        let avg_dec = avg.to_rounded_decimal().expect("representable");
        assert_eq!(avg_dec.round_dp(15), dec("1.438571428367347"));
        assert_eq!(avg_dec, dec("1.4385714283673469388046647229"));
    }

    #[test]
    fn tiny_quantity_and_price_product_never_underflows_to_zero() {
        let q = rat("0.000000000000001");
        let p = rat("0.000000000000001");
        let cost = q
            .checked_mul(&p)
            .expect("mul")
            .checked_add(&q.checked_mul(&p).expect("mul"))
            .expect("add");
        let total_qty = q.checked_add(&q).expect("add");
        let avg = cost.checked_div(&total_qty).expect("non-zero qty");
        assert_eq!(avg.to_rounded_decimal(), Some(dec("0.000000000000001")));
    }

    #[test]
    fn rational_overflow_above_decimal_max_never_clamps_or_truncates() {
        // Regression case: Decimal::MAX + 0.1 must return None (never Decimal::MAX).
        let max_rat = ExactRational::from_non_negative_decimal(Decimal::MAX).expect("max");
        assert_eq!(max_rat.to_exact_decimal(), Some(Decimal::MAX));
        assert_eq!(max_rat.to_rounded_decimal(), Some(Decimal::MAX));

        let max_plus_tenth = max_rat.checked_add(&rat("0.1")).expect("rational add");
        assert_eq!(max_plus_tenth.to_exact_decimal(), None);
        assert_eq!(max_plus_tenth.to_rounded_decimal(), None);

        let max_plus_tiny = max_rat
            .checked_add(&rat("0.0000000000000000000000000001"))
            .expect("rational add");
        assert_eq!(max_plus_tiny.to_exact_decimal(), None);
        assert_eq!(max_plus_tiny.to_rounded_decimal(), None);

        // Quantity precision overflow below Decimal::MAX: 1e12 + 1e-18 (31 digits)
        // must fail to_exact_decimal rather than silently dropping 1e-18.
        let exact_loss = rat("1000000000000")
            .checked_add(&rat("0.000000000000000001"))
            .expect("rational add");
        assert_eq!(exact_loss.to_exact_decimal(), None);
    }

    #[test]
    fn repeating_decimal_weighted_average_and_long_division_match_exact_value() {
        let a = rat("100");
        let b = rat("101");
        let avg1 = a
            .checked_weighted_average(&rat("1"), &b, &rat("2"))
            .expect("302 / 3");
        assert_eq!(
            avg1.to_rounded_decimal(),
            Some((dec("302") / dec("3")).normalize())
        );

        let c = rat("104");
        let avg2 = avg1
            .checked_weighted_average(&rat("1"), &c, &rat("1"))
            .expect("307 / 3");
        assert_eq!(
            avg2.to_rounded_decimal(),
            Some((dec("307") / dec("3")).normalize())
        );

        // Prime denominator > Decimal::MAX so arbitrary-precision long division is forced.
        let big_prime_den = BigUint::from_u128(100_000_000_000_000_000_000_000_000_003_u128);
        let big_prime_half = ExactRational::from_reduced(
            BigUint::from_u128(
                100_000_000_000_000_000_000_000_000_003_u128 * 100
                    + (100_000_000_000_000_000_000_000_000_003_u128 / 2)
                    + 1,
            ),
            big_prime_den.clone(),
        )
        .expect("reduced");
        assert_eq!(big_prime_half.to_rounded_decimal(), Some(dec("100.5")));

        let big_prime_two_thirds = ExactRational::from_reduced(
            BigUint::from_u128(
                100_000_000_000_000_000_000_000_000_003_u128 * 100
                    + (100_000_000_000_000_000_000_000_000_003_u128 / 3) * 2
                    + 2,
            ),
            big_prime_den,
        )
        .expect("reduced");
        assert_eq!(
            big_prime_two_thirds.to_rounded_decimal(),
            Some((dec("302") / dec("3")).normalize())
        );
    }

    fn num_big_to_internal(value: &num_bigint::BigUint) -> BigUint {
        let mut limbs = value.to_u32_digits();
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        BigUint { limbs }
    }

    fn rat_from_num_bigint(num: &num_bigint::BigUint, den: &num_bigint::BigUint) -> ExactRational {
        ExactRational::from_reduced(num_big_to_internal(num), num_big_to_internal(den))
            .expect("non-zero denominator")
    }

    fn max_scale_mantissa(d: Decimal) -> u128 {
        let mut m = d.mantissa().unsigned_abs();
        if m == 0 {
            return 0;
        }
        let mut s = d.scale();
        while s < MAX_DECIMAL_SCALE && m <= MAX_DECIMAL_MANTISSA / 10 {
            m *= 10;
            s += 1;
        }
        m
    }

    /// Independent arbitrary-precision reference oracle built on `num_bigint::BigUint`.
    ///
    /// Evaluates every representable `Decimal` grid `s = 0..=28` directly,
    /// computes exact `|num / den - c|` scaled by `den * 10^28` with zero
    /// intermediate rounding, and selects the global nearest representable
    /// `Decimal` (using round-half-even on exact ties).
    fn reference_nearest_decimal(
        num: &num_bigint::BigUint,
        den: &num_bigint::BigUint,
    ) -> Option<Decimal> {
        use std::collections::BTreeMap;

        use num_bigint::BigUint as RefBigUint;

        let max_mantissa_ref = RefBigUint::from(MAX_DECIMAL_MANTISSA);
        if num > &(den * &max_mantissa_ref) {
            return None;
        }

        let ten = RefBigUint::from(10_u32);
        let mut pow10 = Vec::with_capacity((MAX_DECIMAL_SCALE as usize) + 1);
        pow10.push(RefBigUint::from(1_u32));
        for _ in 0..MAX_DECIMAL_SCALE {
            let next = pow10.last().expect("non-empty") * &ten;
            pow10.push(next);
        }

        // Collect all nearest candidates across all 29 Decimal scales, keyed by
        // exact integer `c * 10^28`.
        let mut candidates: BTreeMap<RefBigUint, Decimal> = BTreeMap::new();
        for s in 0..=MAX_DECIMAL_SCALE {
            let scaled_num = num * &pow10[s as usize];
            let q = &scaled_num / den;
            let scale_to_28 = &pow10[(MAX_DECIMAL_SCALE - s) as usize];

            let mut push_candidate = |mantissa: u128| {
                let d =
                    Decimal::from_i128_with_scale(i128::try_from(mantissa).expect("fits i128"), s)
                        .normalize();
                let scaled_28 = RefBigUint::from(mantissa) * scale_to_28;
                candidates.insert(scaled_28, d);
            };

            if q <= max_mantissa_ref {
                let q_u128 = u128::try_from(&q).expect("<= MAX_DECIMAL_MANTISSA fits u128");
                push_candidate(q_u128);
                if q_u128 < MAX_DECIMAL_MANTISSA {
                    push_candidate(q_u128 + 1);
                }
            } else {
                push_candidate(MAX_DECIMAL_MANTISSA);
            }
        }

        let target = num * &pow10[MAX_DECIMAL_SCALE as usize];
        let mut best_dist: Option<RefBigUint> = None;
        let mut winners: Vec<Decimal> = Vec::new();

        for (scaled_28, candidate) in candidates {
            let cand_scaled = scaled_28 * den;
            let dist = if target >= cand_scaled {
                &target - &cand_scaled
            } else {
                &cand_scaled - &target
            };

            match &best_dist {
                None => {
                    best_dist = Some(dist);
                    winners.clear();
                    winners.push(candidate);
                }
                Some(current_best) => match dist.cmp(current_best) {
                    Ordering::Less => {
                        best_dist = Some(dist);
                        winners.clear();
                        winners.push(candidate);
                    }
                    Ordering::Equal => {
                        winners.push(candidate);
                    }
                    Ordering::Greater => {}
                },
            }
        }

        match winners.as_slice() {
            [only] => Some(*only),
            [lo, hi] => {
                let lo_even = max_scale_mantissa(*lo) % 2 == 0;
                let hi_even = max_scale_mantissa(*hi) % 2 == 0;
                assert_ne!(
                    lo_even, hi_even,
                    "adjacent Decimal neighbors must have opposite parity: lo={lo}, hi={hi}"
                );
                Some(if lo_even { *lo } else { *hi })
            }
            other => panic!(
                "expected 1 or 2 nearest Decimal candidates, got {}",
                other.len()
            ),
        }
    }

    #[test]
    fn mantissa_boundary_product_rounds_to_nearest_decimal() {
        // Mantissa-boundary regression case:
        //   28147.4976710656 * 28147.4976710656 * 1
        //   = (2^48 / 10^10)^2
        //   = 2^96 / 10^20
        //   = 792281625.14264337593543950336
        //
        // Adjacent representable Decimals:
        //   L = 792281625.14264337593543950335  (distance 1e-20)
        //   R = 792281625.1426433759354395034   (distance 4e-20)
        let factor = rat("28147.4976710656");
        let product = factor.checked_mul(&factor).expect("exact rational product");

        assert_eq!(product.to_exact_decimal(), None);
        assert_eq!(
            product.to_rounded_decimal(),
            Some(dec("792281625.14264337593543950335"))
        );

        // Verify the exact left endpoint L = MAX_DECIMAL_MANTISSA / 10^20 is exact.
        let left_exact = rat("792281625.14264337593543950335");
        assert_eq!(
            left_exact.to_exact_decimal(),
            Some(dec("792281625.14264337593543950335"))
        );
        assert_eq!(
            left_exact.to_rounded_decimal(),
            Some(dec("792281625.14264337593543950335"))
        );

        // Sweep across the entire boundary gap (L, R) at scale 19 -> 20:
        //   midpoint = 792281625.142643375935439503375
        let den_1e21 = num_bigint::BigUint::from(10_u32).pow(21);
        let base_num = num_bigint::BigUint::from(MAX_DECIMAL_MANTISSA) * 10_u32;
        let expected_left = dec("792281625.14264337593543950335");
        let expected_right = dec("792281625.1426433759354395034");

        for offset in 0_u32..=50 {
            let num = &base_num + offset;
            let r = rat_from_num_bigint(&num, &den_1e21);
            let actual = r.to_rounded_decimal().expect("within Decimal::MAX");
            // Midpoint is at offset == 25 (2.5e-20 above L); L is odd (..5) and
            // R is even (..4), so round-half-even picks R at offset == 25.
            let expected = if offset < 25 {
                expected_left
            } else {
                expected_right
            };
            assert_eq!(
                actual, expected,
                "boundary gap offset {offset}/50 between {expected_left} and {expected_right}"
            );
            assert_eq!(
                Some(actual),
                reference_nearest_decimal(&num, &den_1e21),
                "must match num-bigint reference at offset {offset}"
            );
        }
    }

    #[test]
    fn round_half_even_tie_cases_across_scales_and_boundaries() {
        use num_bigint::BigUint as RefBigUint;

        let ten = RefBigUint::from(10_u32);
        let max_m = RefBigUint::from(MAX_DECIMAL_MANTISSA);
        let boundary_q = MAX_DECIMAL_MANTISSA / 10;

        // 1. Scale-28 midpoint ties (finest grid, including 0, odd/even, carry to 0,
        //    and BOUNDARY_Q + 0.5 where scale 29 does not exist).
        let scale28_ties: [(u128, Decimal); 8] = [
            (0, dec("0")),
            (1, dec("0.0000000000000000000000000002")),
            (2, dec("0.0000000000000000000000000002")),
            (3, dec("0.0000000000000000000000000004")),
            (9, dec("0.000000000000000000000000001")),
            (10_u128.pow(28) - 1, dec("1")),
            (boundary_q, dec("0.7922816251426433759354395034")),
            (
                MAX_DECIMAL_MANTISSA - 1,
                dec("7.9228162514264337593543950334"),
            ),
        ];
        let den_2e28 = RefBigUint::from(2_u32) * ten.pow(28);
        for (q, expected) in scale28_ties {
            let num = RefBigUint::from(q) * 2_u32 + 1_u32;
            let r = rat_from_num_bigint(&num, &den_2e28);
            assert_eq!(
                r.to_rounded_decimal(),
                Some(expected),
                "scale-28 tie for q={q}"
            );
            assert_eq!(reference_nearest_decimal(&num, &den_2e28), Some(expected));
        }

        // 2. Scale-0 midpoint ties near Decimal::MAX and near BOUNDARY_Q + 1.
        let scale0_ties: [(u128, Decimal); 4] = [
            (
                MAX_DECIMAL_MANTISSA - 1,
                dec("79228162514264337593543950334"),
            ),
            (
                MAX_DECIMAL_MANTISSA - 2,
                dec("79228162514264337593543950334"),
            ),
            (boundary_q + 1, dec("7922816251426433759354395034")),
            (boundary_q + 2, dec("7922816251426433759354395036")),
        ];
        let den_2 = RefBigUint::from(2_u32);
        for (q, expected) in scale0_ties {
            let num = RefBigUint::from(q) * 2_u32 + 1_u32;
            let r = rat_from_num_bigint(&num, &den_2);
            assert_eq!(
                r.to_rounded_decimal(),
                Some(expected),
                "scale-0 tie for q={q}"
            );
            assert_eq!(reference_nearest_decimal(&num, &den_2), Some(expected));
        }

        // 3. Exact boundary-gap midpoint ties at EVERY scale transition s = 0..=27:
        //    L = MAX_DECIMAL_MANTISSA / 10^(s + 1)  (ends in 5 -> odd)
        //    R = (BOUNDARY_Q + 1) / 10^s            (ends in 4 -> even)
        //    midpoint = (2 * MAX_DECIMAL_MANTISSA + 5) / (2 * 10^(s + 1)) -> R.
        for s in 0..MAX_DECIMAL_SCALE {
            let expected_l = Decimal::from_i128_with_scale(
                i128::try_from(MAX_DECIMAL_MANTISSA).expect("fits"),
                s + 1,
            )
            .normalize();
            let expected_r =
                Decimal::from_i128_with_scale(i128::try_from(boundary_q + 1).expect("fits"), s)
                    .normalize();

            // Exact midpoint -> R (even)
            let mid_num = &max_m * 2_u32 + 5_u32;
            let mid_den = RefBigUint::from(2_u32) * ten.pow(s + 1);
            let mid_rat = rat_from_num_bigint(&mid_num, &mid_den);
            assert_eq!(
                mid_rat.to_rounded_decimal(),
                Some(expected_r),
                "exact boundary-gap tie at scale {s} must choose even R"
            );
            assert_eq!(
                reference_nearest_decimal(&mid_num, &mid_den),
                Some(expected_r)
            );

            // Strictly below midpoint by 1 / (2000 * 10^(s + 1)) -> L
            let below_num = &mid_num * 1000_u32 - 1_u32;
            let scaled_den = &mid_den * 1000_u32;
            let below_rat = rat_from_num_bigint(&below_num, &scaled_den);
            assert_eq!(
                below_rat.to_rounded_decimal(),
                Some(expected_l),
                "just below boundary-gap midpoint at scale {s} must choose L"
            );
            assert_eq!(
                reference_nearest_decimal(&below_num, &scaled_den),
                Some(expected_l)
            );

            // Strictly above midpoint by 1 / (2000 * 10^(s + 1)) -> R
            let above_num = &mid_num * 1000_u32 + 1_u32;
            let above_rat = rat_from_num_bigint(&above_num, &scaled_den);
            assert_eq!(
                above_rat.to_rounded_decimal(),
                Some(expected_r),
                "just above boundary-gap midpoint at scale {s} must choose R"
            );
            assert_eq!(
                reference_nearest_decimal(&above_num, &scaled_den),
                Some(expected_r)
            );
        }

        // 4. Normal-grid midpoint ties at intermediate scales (both even q and odd q,
        //    including carry into trailing zero digit).
        for s in 1..MAX_DECIMAL_SCALE {
            let den = RefBigUint::from(2_u32) * ten.pow(s);
            let q_even = 10_u128.pow(28); // even
            let q_odd_carry = 10_u128.pow(28) - 1; // odd, rounds up to 10^28 (even)

            let num_even = RefBigUint::from(q_even) * 2_u32 + 1_u32;
            let exp_even =
                Decimal::from_i128_with_scale(i128::try_from(q_even).expect("fits"), s).normalize();
            assert_eq!(
                rat_from_num_bigint(&num_even, &den).to_rounded_decimal(),
                Some(exp_even)
            );
            assert_eq!(reference_nearest_decimal(&num_even, &den), Some(exp_even));

            let num_odd = RefBigUint::from(q_odd_carry) * 2_u32 + 1_u32;
            assert_eq!(
                rat_from_num_bigint(&num_odd, &den).to_rounded_decimal(),
                Some(exp_even)
            );
            assert_eq!(reference_nearest_decimal(&num_odd, &den), Some(exp_even));
        }
    }

    #[test]
    fn property_to_rounded_decimal_matches_num_bigint_nearest_representable() {
        use num_bigint::BigUint as RefBigUint;

        let ten = RefBigUint::from(10_u32);
        let max_m = RefBigUint::from(MAX_DECIMAL_MANTISSA);

        let mut prng: u64 = 0xD3C1_0A11_2026_1230;
        let mut next_u64 = || -> u64 {
            prng = prng.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = prng;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };

        let mut checked_cases = 0usize;
        let mut overflow_cases = 0usize;

        let mut assert_matches_oracle = |num: RefBigUint, den: RefBigUint, label: &str| {
            let expected = reference_nearest_decimal(&num, &den);
            let actual = rat_from_num_bigint(&num, &den).to_rounded_decimal();
            assert_eq!(
                actual, expected,
                "rounding mismatch ({label}) for num={num}, den={den}"
            );
            if expected.is_none() {
                overflow_cases += 1;
            } else {
                checked_cases += 1;
            }
        };

        // 1. Randomized rationals spanning all 29 scales, including multi-limb
        //    (>128-bit and >200-bit) numerators and denominators, ties, and overflows.
        for case in 0..1_200usize {
            let den_words = ((next_u64() % 5) + 1) as usize;
            let mut den_limbs = Vec::with_capacity(den_words);
            for _ in 0..den_words {
                den_limbs.push((next_u64() & 0xFFFF_FFFF) as u32);
            }
            if den_limbs.iter().all(|&w| w == 0) {
                den_limbs[0] = 1;
            }
            let den = RefBigUint::new(den_limbs);

            let scale = (next_u64() % 30) as u32;
            let raw_hi = u128::from(next_u64());
            let raw_lo = u128::from(next_u64());
            let rand_mantissa = ((raw_hi << 64) | raw_lo) % (MAX_DECIMAL_MANTISSA + 1);

            let num = match case % 6 {
                // Exact rational near a random mantissa at scale `scale % 29`
                0 => {
                    let s = scale % 29;
                    let jitter = next_u64() % 1000;
                    let base = RefBigUint::from(rand_mantissa) * &den + jitter;
                    base / ten.pow(s)
                }
                // Near the scale-transition mantissa boundary `MAX_DECIMAL_MANTISSA / 10^s`
                1 => {
                    let s = (next_u64() % 28) as u32 + 1;
                    let sub_den = &den * ten.pow(s + 2);
                    let offset = (next_u64() % 600) as u32; // spans 0..6 ULPs above L
                    let num = (&max_m * 100_u32 + offset) * &den;
                    assert_matches_oracle(num, sub_den, "random boundary gap");
                    continue;
                }
                // Exact midpoint tie at random scale `0..=28`
                2 => {
                    let s = (next_u64() % 29) as u32;
                    let q = rand_mantissa % MAX_DECIMAL_MANTISSA;
                    let tie_den = RefBigUint::from(2_u32) * ten.pow(s) * &den;
                    let tie_num = (RefBigUint::from(q) * 2_u32 + 1_u32) * &den;
                    assert_matches_oracle(tie_num, tie_den, "random exact tie");
                    continue;
                }
                // Product of two arbitrary 10-dp fill values divided by a random denominator
                3 => {
                    let a = (next_u64() as u128 % 10_u128.pow(19)) + 1;
                    let b = (next_u64() as u128 % 10_u128.pow(19)) + 1;
                    let prod_num = RefBigUint::from(a) * RefBigUint::from(b);
                    let prod_den = ten.pow(20) * ((next_u64() % 97) + 1);
                    assert_matches_oracle(prod_num, prod_den, "random fill product");
                    continue;
                }
                // Tiny sub-1e-28 value near 0 and near 0.5e-28
                4 => {
                    let tiny_den = ten.pow(30) * ((next_u64() % 100) + 1);
                    let tiny_num = RefBigUint::from(next_u64() % 5000);
                    assert_matches_oracle(tiny_num, tiny_den, "tiny near-zero");
                    continue;
                }
                // Near or strictly above Decimal::MAX
                _ => {
                    let delta = (next_u64() % 40) as u32;
                    let near_den = RefBigUint::from(10_u32) * &den;
                    let near_num = if next_u64() & 1 == 0 {
                        (&max_m * 10_u32 + delta) * &den
                    } else {
                        (&max_m * 10_u32 - delta) * &den
                    };
                    assert_matches_oracle(near_num, near_den, "near Decimal::MAX");
                    continue;
                }
            };

            assert_matches_oracle(num, den, "random rational");
        }

        // 2. Targeted sweep around every power-of-10 mantissa boundary and
        //    near `2^96 / 10^s` (the family containing 28147.4976710656^2).
        for s in 1..=MAX_DECIMAL_SCALE {
            let pow_s = ten.pow(s);
            for add in 0_u32..=6 {
                let num = &max_m + add;
                assert_matches_oracle(num, pow_s.clone(), "2^96-1 + add over 10^s");
            }
            for sub in 1_u32..=3 {
                let num = &max_m - sub;
                assert_matches_oracle(num, pow_s.clone(), "2^96-1 - sub over 10^s");
            }
        }

        assert!(
            checked_cases > 1_200,
            "expected >1200 in-range oracle checks, got {checked_cases}"
        );
        assert!(
            overflow_cases > 50,
            "expected >50 above-MAX overflow checks, got {overflow_cases}"
        );
    }

    #[test]
    fn signed_rational_arithmetic_rounding_ties_overflow_and_canonical_zero() {
        use num_bigint::BigUint as RefBigUint;

        // Basic signed arithmetic and cancellation to canonical positive zero.
        let pos_ten = SignedRational::from_non_negative(rat("10"));
        let pos_fourteen = SignedRational::from_non_negative(rat("14"));
        let diff = SignedRational::diff_non_negative(&rat("10"), &rat("14")).expect("diff");
        assert_eq!(diff.to_rounded_decimal(), Some(dec("-4")));
        let back_to_zero = diff
            .checked_add(&SignedRational::from_non_negative(rat("4")))
            .expect("cancel to zero");
        assert!(back_to_zero.is_zero());
        let zero_dec = back_to_zero.to_rounded_decimal().expect("zero");
        assert_eq!(zero_dec, Decimal::ZERO);
        assert!(!zero_dec.is_sign_negative());

        // Exact repeating negative sum cancels cleanly without drift:
        // (-1/3) + (-2/3) = -1, and (-1/3) + (1/3) = 0.
        let neg_third =
            SignedRational::from_parts(true, rat("1").checked_div(&rat("3")).expect("1/3"));
        let neg_two_thirds =
            SignedRational::from_parts(true, rat("2").checked_div(&rat("3")).expect("2/3"));
        assert_eq!(
            neg_third
                .checked_add(&neg_two_thirds)
                .expect("sum")
                .to_rounded_decimal(),
            Some(dec("-1"))
        );
        let cancel_thirds = neg_third
            .checked_add(&SignedRational::from_non_negative(
                rat("1").checked_div(&rat("3")).expect("1/3"),
            ))
            .expect("cancel");
        assert_eq!(cancel_thirds.to_rounded_decimal(), Some(Decimal::ZERO));
        assert!(!cancel_thirds
            .to_rounded_decimal()
            .expect("zero")
            .is_sign_negative());

        // Negative tiny midpoint tie `-0.5e-28` rounds half-even to canonical `+0` (never `-0`).
        let ten = RefBigUint::from(10_u32);
        let den_2e28 = RefBigUint::from(2_u32) * ten.pow(28);
        let neg_half_ulp = SignedRational::from_parts(
            true,
            rat_from_num_bigint(&RefBigUint::from(1_u32), &den_2e28),
        );
        let rounded_zero = neg_half_ulp.to_rounded_decimal().expect("rounds to 0");
        assert_eq!(rounded_zero, Decimal::ZERO);
        assert!(!rounded_zero.is_sign_negative());
        assert_eq!(rounded_zero.to_string(), "0");

        // Negative `-1.5e-28` rounds half-even to `-2e-28`.
        let neg_three_half_ulp = SignedRational::from_parts(
            true,
            rat_from_num_bigint(&RefBigUint::from(3_u32), &den_2e28),
        );
        assert_eq!(
            neg_three_half_ulp.to_rounded_decimal(),
            Some(dec("-0.0000000000000000000000000002"))
        );

        // Negative Decimal::MIN boundary fits, while -(Decimal::MAX + 0.1) overflows to None.
        let min_rat = SignedRational::from_parts(
            true,
            ExactRational::from_non_negative_decimal(Decimal::MAX).expect("max"),
        );
        assert_eq!(min_rat.to_rounded_decimal(), Some(Decimal::MIN));
        let below_min = min_rat
            .checked_sub_non_negative(&rat("0.1"))
            .expect("rational sub");
        assert_eq!(below_min.to_rounded_decimal(), None);

        // Negative mantissa-boundary gap matches symmetric nearest-representable rounding:
        // -(2^96 / 10^20) = -792281625.14264337593543950336 -> -792281625.14264337593543950335
        let factor = rat("28147.4976710656");
        let neg_boundary =
            SignedRational::from_parts(true, factor.checked_mul(&factor).expect("product"));
        assert_eq!(
            neg_boundary.to_rounded_decimal(),
            Some(dec("-792281625.14264337593543950335"))
        );

        // Exact negative boundary-gap midpoint tie at scale 19->20 picks even -R:
        // -792281625.142643375935439503375 -> -792281625.1426433759354395034
        let mid_num = RefBigUint::from(MAX_DECIMAL_MANTISSA) * 2_u32 + 5_u32;
        let mid_den = RefBigUint::from(2_u32) * ten.pow(20);
        let neg_mid = SignedRational::from_parts(true, rat_from_num_bigint(&mid_num, &mid_den));
        assert_eq!(
            neg_mid.to_rounded_decimal(),
            Some(dec("-792281625.1426433759354395034"))
        );

        // Ordering check across signs.
        assert!(diff < SignedRational::zero());
        assert!(SignedRational::zero() < pos_ten);
        assert!(pos_ten < pos_fourteen);
        assert!(neg_two_thirds < neg_third);
    }

    #[test]
    fn property_signed_to_rounded_decimal_matches_signed_num_bigint_oracle() {
        use num_bigint::BigUint as RefBigUint;

        let ten = RefBigUint::from(10_u32);
        let max_m = RefBigUint::from(MAX_DECIMAL_MANTISSA);

        let mut prng: u64 = 0x516E_ED06_2026_1230;
        let mut next_u64 = || -> u64 {
            prng = prng.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = prng;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };

        let mut checked_neg = 0usize;
        let mut checked_overflow = 0usize;

        for case in 0..400usize {
            let negative = (next_u64() & 1) == 1 || case % 3 != 0;
            let den = RefBigUint::from((next_u64() % 100_000) + 1);
            let s = (next_u64() % 29) as u32;
            let raw_hi = u128::from(next_u64());
            let raw_lo = u128::from(next_u64());
            let rand_m = ((raw_hi << 64) | raw_lo) % (MAX_DECIMAL_MANTISSA + 1);

            let (num, full_den) = match case % 4 {
                0 => {
                    // Exact tie at random scale
                    let q = rand_m % MAX_DECIMAL_MANTISSA;
                    (
                        (RefBigUint::from(q) * 2_u32 + 1_u32) * &den,
                        RefBigUint::from(2_u32) * ten.pow(s) * &den,
                    )
                }
                1 => {
                    // Boundary gap
                    let bs = (next_u64() % 28) as u32 + 1;
                    let offset = (next_u64() % 600) as u32;
                    ((&max_m * 100_u32 + offset) * &den, &den * ten.pow(bs + 2))
                }
                2 => {
                    // Near +/- Decimal::MAX
                    let delta = (next_u64() % 30) as u32;
                    let n = if (next_u64() & 1) == 0 {
                        (&max_m * 10_u32 + delta) * &den
                    } else {
                        (&max_m * 10_u32 - delta) * &den
                    };
                    (n, RefBigUint::from(10_u32) * &den)
                }
                _ => {
                    // General signed ratio
                    let n = RefBigUint::from(rand_m) * &den + (next_u64() % 1000);
                    (n, ten.pow(s) * &den)
                }
            };

            let mag_expected = reference_nearest_decimal(&num, &full_den);
            let expected = mag_expected.map(|mag| {
                if mag.is_zero() {
                    Decimal::ZERO
                } else if negative {
                    let mut neg = mag;
                    neg.set_sign_negative(true);
                    neg.normalize()
                } else {
                    mag
                }
            });

            let signed = SignedRational::from_parts(negative, rat_from_num_bigint(&num, &full_den));
            let actual = signed.to_rounded_decimal();
            assert_eq!(actual, expected, "signed oracle mismatch at case {case}");
            if let Some(d) = actual {
                if d.is_zero() {
                    assert!(!d.is_sign_negative(), "must never emit -0");
                }
                if negative {
                    checked_neg += 1;
                }
            } else {
                checked_overflow += 1;
            }
        }

        assert!(checked_neg > 200);
        assert!(checked_overflow > 20);
    }
}
