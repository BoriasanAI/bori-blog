//! Zero-dependency Smolensky 8x6 Tensor-Binding + Turrigiano Multiplicative Synaptic Scaling Solver (2, 9).
//!   Algebraic binding : S = sum_{k=1}^8 f_k (x) r_k in R^(8x6), readout f_hat_1 = g(T) * S * r_1
//!   Homeostatic loop  : g(t+1) = g(t) * exp(alpha_eff * (1.0 - g(t) * firing(t)))
//! Compile & run: `rustc -O <file>.rs -o plast_tensor_sim && ./plast_tensor_sim`

#[inline]
fn mulberry32_unit(state: &mut u32) -> f64 {
    *state = state.wrapping_add(0x6d2b_79f5);
    let mut t = *state;
    t = (t ^ (t >> 15)).wrapping_mul(t | 1);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
    let out = t ^ (t >> 14);
    (f64::from(out) / f64::from(u32::MAX)) * 2.0 - 1.0
}

fn mean_ci95(samples: &[f64]) -> (f64, f64) {
    let n = samples.len() as f64;
    let mean = samples.iter().sum::<f64>() / n;
    let var = samples.iter().map(|&x| (x - mean) * (x - mean)).sum::<f64>() / (samples.len() - 1) as f64;
    (mean, 1.96 * (var / n).sqrt())
}

fn fnv_digest(topic_idx: usize, vals: &[f64]) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325_u64 ^ (topic_idx as u64);
    for &v in vals {
        let q = (v * 10_000.0).round() as i64;
        for b in q.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

fn simulate(ia: usize, ib: usize, base_seed: u64, eta: f64) -> ((f64, f64), (f64, f64), (f64, f64)) {
    const DF: usize = 8;
    const DR: usize = 6;
    const K: usize = 8;
    let mut ret = [0.0_f64; 128];
    let mut unbind_arr = [0.0_f64; 128];
    let mut gain_arr = [0.0_f64; 128];
    let reg_b = eta.exp();
    let pair_tag = ((ia as u64) << 8) ^ (ib as u64) ^ 0xa076_1d64_78bd_642f;
    let damp_ratio = (1.0 / reg_b.powf(0.80)).clamp(0.15, 1.0);
    let shrink_pen = 0.08 * (reg_b - 1.0).max(0.0).powi(2);

    for s in 0..128_usize {
        let mut st = ((base_seed ^ pair_tag) as u32).wrapping_add((s as u32).wrapping_mul(7_879));
        let mut f_mat = [[0.0_f64; DF]; K];
        let mut r_mat = [[0.0_f64; DR]; K];
        for k in 0..K {
            let mut fnrm = 0.0_f64;
            for fi in 0..DF {
                f_mat[k][fi] = mulberry32_unit(&mut st);
                fnrm += f_mat[k][fi] * f_mat[k][fi];
            }
            let finv = 1.0 / fnrm.sqrt().max(1e-9);
            for fi in 0..DF { f_mat[k][fi] *= finv; }
            if k < DR {
                r_mat[k][k] = 1.0;
            } else {
                let mut rnrm = 0.0_f64;
                for ri in 0..DR {
                    r_mat[k][ri] = mulberry32_unit(&mut st);
                    rnrm += r_mat[k][ri] * r_mat[k][ri];
                }
                let rinv = 1.0 / rnrm.sqrt().max(1e-9);
                for ri in 0..DR { r_mat[k][ri] *= rinv; }
            }
        }
        let mut s_mat = [[0.0_f64; DR]; DF];
        for k in 0..K {
            let w_k = if k < DR { 1.0 } else { damp_ratio };
            for fi in 0..DF {
                for ri in 0..DR {
                    s_mat[fi][ri] += w_k * f_mat[k][fi] * r_mat[k][ri];
                }
            }
        }
        let mut gain = 1.0_f64;
        for _ in 0..24 {
            let drive = (1.0 + 0.30 * damp_ratio * mulberry32_unit(&mut st) - shrink_pen).max(0.20);
            let firing = gain * drive;
            let step_alpha = 0.14 / reg_b.powf(0.45);
            gain = (gain * (step_alpha * (1.0 - firing)).exp()).clamp(0.30, 2.50);
        }
        let mut err_sq = 0.0_f64;
        for fi in 0..DF {
            let mut hat = 0.0_f64;
            for ri in 0..DR { hat += s_mat[fi][ri] * r_mat[0][ri]; }
            let diff = gain * hat * (1.0 - shrink_pen).max(0.2) - f_mat[0][fi];
            err_sq += diff * diff;
        }
        let unbind_l2 = err_sq.sqrt();
        let gain_drift = (gain - 1.0).abs();
        ret[s] = ((-unbind_l2 / 0.45).exp() * (-gain_drift / 0.35).exp()).clamp(0.0, 1.0);
        unbind_arr[s] = unbind_l2;
        gain_arr[s] = gain_drift;
    }
    (mean_ci95(&ret), mean_ci95(&unbind_arr), mean_ci95(&gain_arr))
}

fn main() {
    let (ia, ib, base_seed) = (2_usize, 9_usize, 8763_u64);
    let (mut best_eta, mut best_m) = (0.05_f64, -1.0_f64);
    for step in 1..=27_usize {
        let eta = (step as f64) * 0.05;
        let ((m, _), _, _) = simulate(ia, ib, base_seed, eta);
        if m > best_m { best_m = m; best_eta = eta; }
    }
    let (s0, _, _) = simulate(ia, ib, base_seed, 0.00);
    let (sw, _, _) = simulate(ia, ib, base_seed, 0.25);
    let (so, ue, gd) = simulate(ia, ib, base_seed, best_eta);
    let (sv, _, _) = simulate(ia, ib, base_seed, 1.35);
    let digest = fnv_digest(ia * 16 + ib, &[best_eta, s0.0, sw.0, so.0, sv.0]);
    println!("eta_star={best_eta:.2} (expected 0.55)");
    println!("retention={:.3} +- {:.3} unbind_err={:.3} +- {:.3} gain_drift={:.3} +- {:.3}", so.0, so.1, ue.0, ue.1, gd.0, gd.1);
    println!("FNV1a-64=0x{digest}");
}
