#!/usr/bin/env python3
"""Synthesize an original EDM sample pack from oscillators and seeded noise.

No recorded samples, presets or third-party audio are used anywhere: every
sound below is computed from sine/saw/square oscillators, white noise and
filters, so the pack has no upstream rights to clear.

usage: python gen_edm.py OUT_DIR

Needs numpy and scipy. Writes 44.1 kHz / 16-bit / stereo WAV files (TPDF
dither), SFZ maps for every melodic instrument and a GM drum kit,
manifest.csv, README.md and a copy of this script into OUT_DIR.
Every random source is seeded from the sound's name, so a rebuild with the
same numpy/scipy versions gives the same audio.
"""
import csv
import os
import shutil
import sys
import wave
import zlib

import numpy as np
from scipy import signal

SR = 44100               # output sample rate
OS = 2                   # synthesis oversampling factor (anti-aliasing)
FS = SR * OS             # synthesis sample rate
PEAK = 10 ** (-1 / 20)   # -1 dBFS
LICENSE = ("Original sound synthesized by gen_edm.py (no third-party samples); "
           "dedicated to the public domain under CC0 1.0 by the asset-pack owner")
NOTE_NAMES = ["c", "cs", "d", "ds", "e", "f", "fs", "g", "gs", "a", "as", "b"]
DC_SOS = signal.butter(1, 5.0, btype="highpass", fs=SR, output="sos")


# ------------------------------------------------------------------ helpers
def mtof(m):
    return 440.0 * 2.0 ** ((m - 69) / 12.0)


def note_name(m):
    """MIDI note -> name with C4 = 60 and sharps as 's' (61 -> cs4)."""
    return f"{NOTE_NAMES[m % 12]}{m // 12 - 1}"


def rng_for(key):
    return np.random.default_rng(zlib.crc32(key.encode()))


def tt(dur):
    return np.arange(int(round(dur * FS))) / FS


def st(x):
    """Mono -> stereo (2, n)."""
    return np.vstack([x, x])


def sat(x, drive):
    return np.tanh(drive * x) / np.tanh(drive)


def fade_out(x, sec, rate=FS):
    n = min(int(sec * rate), x.shape[-1])
    if n > 1:
        x = x.copy()
        x[..., -n:] *= 0.5 * (1 + np.cos(np.linspace(0, np.pi, n)))
    return x


def sus_env(t, attack, release, dur, decay_to=1.0, decay_tau=None, curve="lin"):
    """Attack, optional decay to a sustain level, cosine release ending at dur."""
    a = np.clip(t / attack, 0.0, 1.0) if attack > 0 else np.ones_like(t)
    e = np.sin(0.5 * np.pi * a) ** 2 if curve == "sin2" else a
    if decay_tau:
        e = e * (decay_to + (1 - decay_to) * np.exp(-t / decay_tau))
    r0 = dur - release
    m = t > r0
    e[m] *= 0.5 * (1 + np.cos(np.pi * np.clip((t[m] - r0) / release, 0, 1)))
    return e


# ------------------------------------------------------------------ filters
def _butter(x, kind, freq, order):
    sos = signal.butter(order, freq, btype=kind, fs=FS, output="sos")
    return signal.sosfilt(sos, x, axis=-1)


def hp(x, f, order=2):
    return _butter(x, "highpass", f, order)


def lp(x, f, order=2):
    return _butter(x, "lowpass", min(f, 0.45 * FS), order)


def bp(x, lo, hi, order=2):
    return _butter(x, "bandpass", [lo, min(hi, 0.45 * FS)], order)


def svf(x, fc, q=0.707, mode="lp"):
    """Topology-preserving state-variable filter (Zavalishin) with a cutoff
    that may change every sample. mode: lp, bp (unity peak) or hp."""
    n = len(x)
    fc = np.clip(np.broadcast_to(np.asarray(fc, dtype=float), (n,)), 10.0, 0.45 * FS)
    g = np.tan(np.pi * fc / FS)
    k = 1.0 / q
    a1 = 1.0 / (1.0 + g * (g + k))
    a2 = g * a1
    a3 = g * a2
    xs, A1, A2, A3 = x.tolist(), a1.tolist(), a2.tolist(), a3.tolist()
    lo = [0.0] * n
    bd = [0.0] * n
    ic1 = ic2 = 0.0
    for i in range(n):
        v3 = xs[i] - ic2
        v1 = A1[i] * ic1 + A2[i] * v3
        v2 = ic2 + A2[i] * ic1 + A3[i] * v3
        ic1 = 2.0 * v1 - ic1
        ic2 = 2.0 * v2 - ic2
        lo[i] = v2
        bd[i] = v1
    lo = np.asarray(lo)
    bd = np.asarray(bd)
    if mode == "lp":
        return lo
    if mode == "bp":
        return bd * k
    return x - k * bd - lo


# -------------------------------------------------------------- oscillators
def _phase(freq, n, ph0=0.0):
    inc = np.broadcast_to(np.asarray(freq, dtype=float) / FS, (n,))
    ph = (ph0 + np.concatenate(([0.0], np.cumsum(inc[:-1])))) % 1.0
    return ph, inc


def _blep(t, dt):
    y = np.zeros_like(t)
    m = t < dt
    x = t[m] / dt[m]
    y[m] = x + x - x * x - 1.0
    m = t > 1.0 - dt
    x = (t[m] - 1.0) / dt[m]
    y[m] = x * x + x + x + 1.0
    return y


def sine(freq, n, ph0=0.0):
    ph, _ = _phase(freq, n, ph0)
    return np.sin(2 * np.pi * ph)


def saw(freq, n, ph0=0.0):
    """PolyBLEP band-limited sawtooth (rendered at 2x, so residual aliasing is tiny)."""
    ph, dt = _phase(freq, n, ph0)
    return 2.0 * ph - 1.0 - _blep(ph, dt)


def bl_square(f, n, ph0=0.0, top=20000.0):
    """Additive square wave: odd harmonics only up to `top` Hz (exactly band-limited)."""
    t = np.arange(n) / FS
    out = np.zeros(n)
    k = 1
    while k * f < top:
        out += np.sin(2 * np.pi * k * (f * t + ph0)) / k
        k += 2
    return out * (4 / np.pi)


def reverb(x2, key, rt60=1.5, mix=0.25, predelay=0.012, lp_hz=7000.0):
    """Synthetic reverb: convolve with seeded, exponentially decaying stereo noise."""
    rng = rng_for("verb:" + key)
    n = int(rt60 * 1.1 * FS)
    t = np.arange(n) / FS
    ir = rng.standard_normal((2, n)) * np.exp(-t * 6.91 / rt60)
    ir = lp(ir, lp_hz)
    ir /= np.sqrt(np.sum(ir ** 2, axis=-1, keepdims=True))
    pd = int(predelay * FS)
    out = x2.copy()
    for c in range(2):
        wet = signal.fftconvolve(x2[c], ir[c])[: x2.shape[1] - pd]
        out[c, pd:] += mix * wet
    return out


# -------------------------------------------------------------------- drums
def kick(key, f_hi, f_lo, ptau, atau, dur, click=0.3, drive=1.0, hold=0.0, lp_hz=None, click_hp=1500.0):
    rng = rng_for(key)
    t = tt(dur)
    n = len(t)
    f = f_lo + (f_hi - f_lo) * np.exp(-t / ptau)
    x = sine(f, n) * np.exp(-np.maximum(t - hold, 0.0) / atau)
    if click:
        nz = hp(rng.standard_normal(n), click_hp) * np.exp(-t / 0.0025)
        x = x + click * nz / np.max(np.abs(nz))
    if drive != 1.0:
        x = sat(x, drive)
    if lp_hz:
        x = lp(x, lp_hz)
    return fade_out(st(x), 0.02)


def snare(key, tones, ttau, n_lo, n_hi, ntau, namt, dur, drop=0.0, drop_tau=0.012,
          drive=1.0, lp_hz=None, verb=None):
    rng = rng_for(key)
    t = tt(dur)
    n = len(t)
    body = np.zeros(n)
    for f, a in tones:
        body += a * sine(f * (1 + drop * np.exp(-t / drop_tau)), n)
    body *= np.exp(-t / ttau)
    nz = bp(rng.standard_normal(n), n_lo, n_hi)
    nz = nz / np.std(nz) * np.exp(-t / ntau)
    x = body + namt * nz
    if drive != 1.0:
        x = sat(x, drive)
    if lp_hz:
        x = lp(x, lp_hz)
    x = st(x)
    if verb:
        x = reverb(x, key, *verb)
    return fade_out(x, 0.02)


def clap(key, layers, dur, stereo=False, verb=None):
    """layers: (center_hz, bursts, spacing_s, burst_tau, tail_tau, gain)."""
    rng = rng_for(key)
    t = tt(dur)
    n = len(t)
    chans = []
    for _ in range(2 if stereo else 1):
        x = np.zeros(n)
        for fc, nb, sp, btau, ttau, g in layers:
            env = np.zeros(n)
            for i in range(nb):
                m = t >= i * sp
                tau = ttau if i == nb - 1 else btau
                env[m] = np.maximum(env[m], np.exp(-(t[m] - i * sp) / tau))
            nz = bp(rng.standard_normal(n), fc / 1.6, fc * 1.6)
            x += g * nz / np.std(nz) * env
        chans.append(x)
    x = np.vstack(chans) if stereo else st(chans[0])
    if verb:
        x = reverb(x, key, *verb)
    return fade_out(x, 0.02)


HAT_F = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0]   # 808-style metal oscillator set


def metal(key, n, mult, chan):
    rng = rng_for(f"{key}:metal{chan}")
    return sum(bl_square(f * mult, n, rng.random()) for f in HAT_F) / 6.0


def cymbal(key, mult, hp_hz, dur, env_fn, noise=0.2, lp_hz=16000.0, bell=None, stereo=False):
    t = tt(dur)
    n = len(t)
    chans = []
    for c in range(2 if stereo else 1):
        rng = rng_for(f"{key}:noise{c}")
        x = metal(key, n, mult * (1 + 0.006 * c), c) + noise * 0.5 * rng.standard_normal(n)
        x = lp(hp(x, hp_hz, 4), lp_hz, 2)
        x = x * env_fn(t)
        if bell:
            freqs, amp, btau = bell
            x = x + amp * sum(sine(f * (1 + 0.002 * c), n, rng.random()) for f in freqs) / len(freqs) * np.exp(-t / btau)
        chans.append(x)
    x = np.vstack(chans) if stereo else st(chans[0])
    return fade_out(x, 0.02)


def cowbell(key, dur=0.5):
    t = tt(dur)
    n = len(t)
    x = bl_square(540.0, n, 0.0) + bl_square(800.0, n, 0.25)
    x = bp(x, 500.0, 2800.0)
    x = x * (0.65 * np.exp(-t / 0.012) + 0.35 * np.exp(-t / 0.11))
    return fade_out(st(x), 0.02)


def rim(key, dur=0.15):
    rng = rng_for(key)
    t = tt(dur)
    n = len(t)
    x = sine(1720.0, n) * np.exp(-t / 0.0055) + 0.6 * sine(480.0, n) * np.exp(-t / 0.009)
    x = x + 0.3 * hp(rng.standard_normal(n), 2000.0) * np.exp(-t / 0.0015)
    x = sat(hp(x, 300.0), 2.0)
    return fade_out(st(x), 0.01)


def clave(key, dur=0.2):
    t = tt(dur)
    n = len(t)
    x = sine(2480.0, n) * np.exp(-t / 0.022) * np.clip(t / 0.0005, 0, 1)
    return fade_out(st(x), 0.01)


def shaker(key, rise, tau, dur):
    t = tt(dur)
    n = len(t)
    chans = []
    for c in range(2):
        rng = rng_for(f"{key}:{c}")
        x = bp(rng.standard_normal(n), 4500.0, 15000.0)
        env = np.where(t < rise, (t / rise) ** 2, np.exp(-(t - rise) / tau))
        chans.append(x * env)
    return fade_out(np.vstack(chans), 0.01)


def tom(key, f, tau, dur):
    rng = rng_for(key)
    t = tt(dur)
    n = len(t)
    x = sine(f * (1 + 0.35 * np.exp(-t / 0.04)), n) * np.exp(-t / tau)
    x = x + 0.08 * lp(rng.standard_normal(n), 3000.0) * np.exp(-t / 0.01)
    return fade_out(st(sat(x, 1.3)), 0.02)


def perc_zap(key, dur=0.35):
    t = tt(dur)
    x = sine(120.0 + 3200.0 * np.exp(-t / 0.018), len(t)) * np.exp(-t / 0.07)
    return fade_out(st(x), 0.01)


def perc_blip(key, dur=0.2):
    t = tt(dur)
    n = len(t)
    mod = sine(2500.0, n)
    ph, _ = _phase(1250.0, n)
    x = np.sin(2 * np.pi * ph + 2.0 * np.exp(-t / 0.01) * mod) * np.exp(-t / 0.035)
    return fade_out(st(x), 0.01)


def perc_snap(key, dur=0.15):
    rng = rng_for(key)
    t = tt(dur)
    n = len(t)
    env = np.maximum(np.exp(-t / 0.006), np.where(t >= 0.007, 0.6 * np.exp(-(t - 0.007) / 0.012), 0))
    x = bp(rng.standard_normal(n), 1500.0, 4000.0) * env
    return fade_out(st(x), 0.01)


def _hat_env(tau, tau2=None, a2=0.0, attack=0.0):
    def f(t):
        e = np.exp(-t / tau)
        if tau2:
            e = (1 - a2) * e + a2 * np.exp(-t / tau2)
        if attack:
            e = e * np.clip(t / attack, 0, 1)
        return e
    return f


DRUMS = [
    # file stem, kind, description, builder(key)
    ("kick_808_long", "kick", "808-style long boom kick: sine swept 160 to 49 Hz, long decay",
     lambda k: kick(k, 160, 49, 0.03, 0.6, 2.2, click=0.12, drive=1.3)),
    ("kick_808_short", "kick", "808-style kick with a shorter decay",
     lambda k: kick(k, 170, 50, 0.028, 0.25, 1.0, click=0.15, drive=1.3)),
    ("kick_909", "kick", "909-style punchy kick: fast sweep 230 to 55 Hz, noise click, light drive",
     lambda k: kick(k, 230, 55, 0.018, 0.2, 0.8, click=0.4, drive=1.8, hold=0.02)),
    ("kick_909_tuned_up", "kick", "909-style kick tuned higher and tighter",
     lambda k: kick(k, 260, 63, 0.016, 0.18, 0.7, click=0.45, drive=1.8, hold=0.02)),
    ("kick_house", "kick", "House kick: round 180 to 50 Hz body, soft click",
     lambda k: kick(k, 180, 50, 0.025, 0.3, 0.9, click=0.25, drive=1.5)),
    ("kick_house_deep", "kick", "Deep house kick: lower, longer, darker",
     lambda k: kick(k, 150, 45, 0.03, 0.4, 1.5, click=0.15, drive=1.3, lp_hz=6000)),
    ("kick_techno_hard", "kick", "Hard techno kick: heavily driven 300 to 52 Hz sweep",
     lambda k: kick(k, 300, 52, 0.02, 0.18, 1.0, click=0.4, drive=6.0, hold=0.05, lp_hz=7000)),
    ("kick_trap_punchy", "kick", "Trap kick: punchy click, medium boom",
     lambda k: kick(k, 220, 50, 0.022, 0.35, 1.4, click=0.35, drive=2.0)),
    ("kick_dnb_tight", "kick", "Drum and bass kick: tight, fast pitch drop, short",
     lambda k: kick(k, 260, 62, 0.012, 0.13, 0.5, click=0.5, drive=1.8)),
    ("kick_lofi_soft", "kick", "Lo-fi kick: soft, lowpassed at 2.5 kHz",
     lambda k: kick(k, 140, 50, 0.03, 0.25, 0.8, click=0.05, drive=1.2, lp_hz=2500)),
    ("snare_808", "snare", "808-style snare: 180 + 330 Hz tones and band-passed noise",
     lambda k: snare(k, [(180, 1.0), (330, 0.6)], 0.05, 1800, 9000, 0.09, 0.35, 0.5)),
    ("snare_909", "snare", "909-style snare: pitched tones with a drop, brighter longer noise",
     lambda k: snare(k, [(190, 1.0), (345, 0.5)], 0.06, 1200, 10000, 0.13, 0.45, 0.6, drop=0.3)),
    ("snare_trap_snappy", "snare", "Trap snare: snappy bright noise, short room",
     lambda k: snare(k, [(210, 1.0)], 0.04, 2500, 14000, 0.11, 0.5, 0.7, drop=0.5, drive=2.0,
                     verb=(0.6, 0.18, 0.008, 9000.0))),
    ("snare_dnb", "snare", "Drum and bass snare: tight crack, driven",
     lambda k: snare(k, [(240, 1.0), (410, 0.4)], 0.035, 3000, 15000, 0.08, 0.45, 0.4, drop=0.6, drive=2.5)),
    ("snare_lofi", "snare", "Lo-fi snare: dark, soft, gently saturated",
     lambda k: snare(k, [(185, 1.0)], 0.06, 900, 4500, 0.15, 0.4, 0.6, drive=1.3, lp_hz=5000)),
    ("clap_808", "clap", "808-style clap: four short noise bursts at 1.1 kHz and a tail",
     lambda k: clap(k, [(1100, 4, 0.009, 0.003, 0.07, 1.0)], 0.5)),
    ("clap_big_layered", "clap", "Big layered clap: two band layers, stereo, with room",
     lambda k: clap(k, [(900, 4, 0.011, 0.004, 0.15, 1.0), (1900, 5, 0.008, 0.003, 0.12, 0.8)], 1.2,
                    stereo=True, verb=(0.8, 0.3, 0.01, 7000.0))),
    ("clap_tight", "clap", "Tight clap: two bursts, short tail",
     lambda k: clap(k, [(1500, 2, 0.006, 0.002, 0.035, 1.0)], 0.25)),
    ("hat_closed_808", "hat_closed", "808-style closed hat: six square oscillators, high-passed",
     lambda k: cymbal(k, 1.0, 7000, 0.25, _hat_env(0.025), noise=0.2)),
    ("hat_closed_tight", "hat_closed", "Tight bright closed hat",
     lambda k: cymbal(k, 1.15, 9000, 0.15, _hat_env(0.015), noise=0.35)),
    ("hat_closed_soft", "hat_closed", "Soft darker closed hat",
     lambda k: cymbal(k, 0.9, 6000, 0.3, _hat_env(0.04), noise=0.3, lp_hz=10000)),
    ("hat_open_808", "hat_open", "808-style open hat",
     lambda k: cymbal(k, 1.0, 7000, 1.2, _hat_env(0.28), noise=0.2, stereo=True)),
    ("hat_open_noisy", "hat_open", "Noisier, longer open hat",
     lambda k: cymbal(k, 1.07, 6500, 1.6, _hat_env(0.45), noise=0.6, stereo=True)),
    ("hat_pedal", "hat_pedal", "Pedal hat: short soft chick",
     lambda k: cymbal(k, 1.0, 5000, 0.15, _hat_env(0.012, attack=0.002), noise=0.25, lp_hz=11000)),
    ("ride", "ride", "Ride cymbal: metal oscillators plus bell partials, long decay",
     lambda k: cymbal(k, 1.35, 3500, 3.0, _hat_env(0.02, 1.1, 0.75), noise=0.15,
                      bell=([2960.0, 4410.0, 5870.0], 0.35, 0.6), stereo=True)),
    ("crash", "crash", "Crash cymbal: dense metal and noise, long decay",
     lambda k: cymbal(k, 1.62, 4000, 3.0, _hat_env(0.05, 0.9, 0.6, attack=0.002), noise=0.9, stereo=True)),
    ("cowbell_808", "cowbell", "808-style cowbell: 540 and 800 Hz squares, band-passed",
     lambda k: cowbell(k)),
    ("rim_808", "rim", "808-style rimshot: 1.72 kHz and 480 Hz pings with a click",
     lambda k: rim(k)),
    ("clave_808", "clave", "808-style clave: 2.48 kHz ping",
     lambda k: clave(k)),
    ("shaker_short", "shaker", "Short shaker: high band-passed noise swell",
     lambda k: shaker(k, 0.015, 0.03, 0.18)),
    ("shaker_long", "shaker", "Longer shaker",
     lambda k: shaker(k, 0.04, 0.08, 0.35)),
    ("tom_low_808", "tom", "808-style low tom, 82 Hz",
     lambda k: tom(k, 82.0, 0.32, 1.2)),
    ("tom_mid_808", "tom", "808-style mid tom, 120 Hz",
     lambda k: tom(k, 120.0, 0.26, 1.0)),
    ("tom_high_808", "tom", "808-style high tom, 175 Hz",
     lambda k: tom(k, 175.0, 0.2, 0.8)),
    ("perc_zap", "perc", "Electronic zap: fast sine sweep 3.3 kHz down to 120 Hz",
     lambda k: perc_zap(k)),
    ("perc_blip", "perc", "FM blip: short 1.25 kHz tone with a decaying modulator",
     lambda k: perc_blip(k)),
    ("perc_snap", "perc", "Snap: two band-passed noise bursts",
     lambda k: perc_snap(k)),
]

# GM drum note -> sample, and choke groups (closed/pedal hats stop the open hat)
GM_KIT = [
    (35, "kick_house", "Acoustic Bass Drum"), (36, "kick_909", "Bass Drum 1"), (37, "rim_808", "Side Stick"),
    (38, "snare_909", "Acoustic Snare"), (39, "clap_808", "Hand Clap"), (40, "snare_808", "Electric Snare"),
    (41, "tom_low_808", "Low Floor Tom"), (42, "hat_closed_808", "Closed Hi-Hat"), (43, "tom_low_808", "High Floor Tom"),
    (44, "hat_pedal", "Pedal Hi-Hat"), (45, "tom_mid_808", "Low Tom"), (46, "hat_open_808", "Open Hi-Hat"),
    (47, "tom_mid_808", "Low-Mid Tom"), (48, "tom_high_808", "Hi-Mid Tom"), (49, "crash", "Crash Cymbal 1"),
    (50, "tom_high_808", "High Tom"), (51, "ride", "Ride Cymbal 1"), (56, "cowbell_808", "Cowbell"),
    (70, "shaker_short", "Maracas"), (75, "clave_808", "Claves"),
]


# --------------------------------------------------------------- instruments
def i_bass_808(m, dur, key):
    f0 = mtof(m)
    t = tt(dur)
    x = sine(f0 * (1 + 0.5 * np.exp(-t / 0.012)), len(t))
    amp = np.exp(-t / 1.0) * np.clip(t / 0.002, 0, 1)
    x = np.tanh(2.5 * x * amp) / np.tanh(2.5)
    return fade_out(st(x), 0.3)


def i_sub_bass(m, dur, key):
    t = tt(dur)
    x = sine(mtof(m), len(t)) * sus_env(t, 0.006, 0.3, dur, decay_to=0.85, decay_tau=1.5)
    return st(x)


def i_reese(m, dur, key):
    f0 = mtof(m)
    t = tt(dur)
    n = len(t)
    rng = rng_for(key)
    chans = []
    for _ in range(2):
        x = 0.5 * (saw(f0 * 2 ** (-10 / 1200), n, rng.random()) + saw(f0 * 2 ** (10 / 1200), n, rng.random()))
        x = x + 0.35 * sine(f0, n)
        x = sat(lp(x, 500.0 + 4.0 * f0, 4), 1.6)
        chans.append(x)
    return np.vstack(chans) * sus_env(t, 0.01, 0.4, dur)


def i_acid(m, dur, key):
    f0 = mtof(m)
    t = tt(dur)
    x = saw(f0, len(t))
    fc = f0 * 1.6 + 2600.0 * np.exp(-t / 0.16)
    y = svf(x, fc, q=6.0, mode="lp")
    y = svf(y, fc * 1.2, q=0.7, mode="lp")
    y = sat(1.5 * y, 2.0)
    amp = (0.45 + 0.55 * np.exp(-t / 0.5)) * sus_env(t, 0.003, 0.25, dur)
    return st(y * amp)


def i_supersaw(m, dur, key):
    f0 = mtof(m)
    t = tt(dur)
    n = len(t)
    rng = rng_for(key)
    det = [-28, -17, -8, 0, 8, 17, 28]
    amp = [0.55, 0.7, 0.85, 1.0, 0.85, 0.7, 0.55]
    pan = np.linspace(-1, 1, 7)
    L = np.zeros(n)
    R = np.zeros(n)
    for d, a, p in zip(det, amp, pan):
        s = a * saw(f0 * 2 ** (d / 1200), n, rng.random())
        L += s * np.cos((p + 1) * np.pi / 4)
        R += s * np.sin((p + 1) * np.pi / 4)
    x = lp(hp(np.vstack([L, R]), max(0.6 * f0, 30.0)), 9000.0)
    return x * sus_env(t, 0.008, 0.4, dur, decay_to=0.8, decay_tau=0.3)


def i_pluck(m, dur, key):
    f0 = mtof(m)
    t = tt(dur)
    n = len(t)
    rng = rng_for(key)
    common = 0.6 * saw(f0, n, rng.random())
    fc = f0 * 1.3 + 6500.0 * np.exp(-t / 0.06)
    chans = []
    for d in (-5, 5):
        x = common + 0.5 * saw(f0 * 2 ** (d / 1200), n, rng.random())
        chans.append(svf(x, fc, q=1.4, mode="lp"))
    amp = np.exp(-t / 0.5) * np.clip(t / 0.002, 0, 1)
    return fade_out(np.vstack(chans) * amp, 0.1)


def i_pad(m, dur, key):
    f0 = mtof(m)
    t = tt(dur)
    n = len(t)
    rng = rng_for(key)
    det = [-20, -9, 0, 9, 20]
    amp = [0.7, 0.85, 1.0, 0.85, 0.7]
    pan = [-1.0, -0.5, 0.0, 0.5, 1.0]
    L = np.zeros(n)
    R = np.zeros(n)
    for d, a, p in zip(det, amp, pan):
        s = a * saw(f0 * 2 ** (d / 1200), n, rng.random())
        L += s * np.cos((p + 1) * np.pi / 4)
        R += s * np.sin((p + 1) * np.pi / 4)
    x = lp(np.vstack([L, R]), 1500.0 + 1.5 * f0)
    return x * sus_env(t, 0.9, 1.5, dur, curve="sin2")


def i_fm_keys(m, dur, key):
    f0 = mtof(m)
    t = tt(dur)
    n = len(t)
    i0 = 3.2 * float(np.clip(1 - (m - 48) / 80, 0.4, 1.0))
    idx = 0.25 + i0 * np.exp(-t / 0.3)
    chans = []
    for d in (-1.5, 1.5):
        fc = f0 * 2 ** (d / 1200)
        mod = sine(3.0 * fc, n)
        ph, _ = _phase(fc, n)
        chans.append(np.sin(2 * np.pi * ph + idx * mod))
    amp = np.exp(-t / 1.0) * np.clip(t / 0.002, 0, 1)
    return fade_out(np.vstack(chans) * amp, 0.2)


def i_organ(m, dur, key):
    f0 = mtof(m)
    t = tt(dur)
    n = len(t)
    rng = rng_for(key)
    harm = [1, 2, 3, 4, 6, 8]
    wts = [1.0, 0.85, 0.55, 0.4, 0.25, 0.15]
    L = np.zeros(n)
    R = np.zeros(n)
    for h, w in zip(harm, wts):
        if f0 * h >= 18000:
            continue
        p = rng.random()
        L += w * sine(f0 * h, n, p)
        R += w * sine(f0 * h, n, p + 0.1 * (rng.random() - 0.5))
    click = 0.15 * bp(rng.standard_normal(n), 1000.0, 6000.0) * np.exp(-t / 0.002)
    amp = np.exp(-t / 0.5) * np.clip(t / 0.002, 0, 1)
    return fade_out((np.vstack([L, R]) + click) * amp, 0.1)


INSTRUMENTS = [
    # name, lowest sample note, highest sample note, seconds, sfz ampeg_release, builder, description
    ("bass_808", 24, 48, 3.5, 0.3, i_bass_808,
     "808 bass: sine with a short pitch knock, tanh saturation, long decay"),
    ("sub_bass", 24, 48, 3.0, 0.25, i_sub_bass,
     "Clean sine sub bass, about 3 s sustain"),
    ("reese_bass", 24, 51, 3.5, 0.4, i_reese,
     "Reese bass: two saws detuned +-10 cents plus a sine sub, 24 dB lowpass, light drive"),
    ("acid_bass", 24, 54, 2.5, 0.15, i_acid,
     "303-style acid bass: saw into a resonant lowpass with a decaying filter envelope, driven"),
    ("supersaw_lead", 48, 84, 3.5, 0.4, i_supersaw,
     "Supersaw lead: 7 detuned saws spread across the stereo field"),
    ("pluck", 48, 84, 2.0, 0.3, i_pluck,
     "Pluck: saws through a lowpass with a fast filter decay"),
    ("pad", 36, 84, 6.0, 1.5, i_pad,
     "Supersaw pad: 5 detuned saws, slow attack, lowpassed, wide"),
    ("fm_bell_keys", 48, 96, 4.0, 0.8, i_fm_keys,
     "2-operator FM bell/keys (carrier:modulator 1:3), bright attack decaying to a soft tone"),
    ("organ_stab", 48, 84, 2.0, 0.2, i_organ,
     "House organ stab: additive drawbar-style harmonics with key click, decaying"),
]
STEP = 3


# ----------------------------------------------------------------------- fx
def fx_riser(key, dur):
    t = tt(dur)
    n = len(t)
    fc = 150.0 * (14000.0 / 150.0) ** ((t / dur) ** 1.3)
    chans = []
    for c in range(2):
        nz = rng_for(f"{key}:{c}").standard_normal(n)
        chans.append(svf(nz, fc, q=2.5, mode="lp"))
    x = hp(np.vstack(chans), 80.0) * (0.03 + 0.97 * (t / dur) ** 2)
    return fade_out(x, 0.01)


def fx_downlifter(key, dur):
    t = tt(dur)
    n = len(t)
    fc = 14000.0 * (150.0 / 14000.0) ** ((t / dur) ** 0.7)
    chans = []
    for c in range(2):
        nz = rng_for(f"{key}:{c}").standard_normal(n)
        chans.append(svf(nz, fc, q=2.5, mode="lp"))
    x = hp(np.vstack(chans), 80.0) * (1 - t / dur) ** 1.5 * np.clip(t / 0.005, 0, 1)
    return fade_out(x, 0.02)


def fx_impact_boom(key, dur=3.0):
    rng = rng_for(key)
    t = tt(dur)
    n = len(t)
    sub = sine(32.0 + 70.0 * np.exp(-t / 0.25), n) * np.exp(-t / 0.9)
    nz = 0.6 * lp(rng.standard_normal(n), 3000.0) * np.exp(-t / 0.04)
    x = reverb(st(sat(sub + nz, 1.5)), key, 2.5, 0.35, 0.01, 4000.0)
    return fade_out(x, 0.05)


def fx_impact_hit(key, dur=3.0):
    rng = rng_for(key)
    t = tt(dur)
    n = len(t)
    sub = sine(50.0 + 70.0 * np.exp(-t / 0.05), n) * np.exp(-t / 0.4)
    nz = bp(rng.standard_normal(n), 200.0, 9000.0)
    nz = nz / np.std(nz) * np.exp(-t / 0.08) * 0.5
    x = reverb(st(sat(sub + nz, 1.4)), key, 2.0, 0.5, 0.01, 8000.0)
    return fade_out(x, 0.05)


def fx_sub_drop(key, dur=2.5):
    t = tt(dur)
    f = 150.0 * (30.0 / 150.0) ** np.clip(t / 2.2, 0, 1)
    x = sine(f, len(t)) * np.clip(t / 0.005, 0, 1) * (1 - t / dur) ** 0.8
    return fade_out(st(sat(x, 1.2)), 0.03)


def fx_reverse_crash(key, dur=3.0):
    x = cymbal(key, 1.62, 4000, dur, _hat_env(0.05, 0.9, 0.6, attack=0.002), noise=0.9, stereo=True)
    x = x[:, ::-1].copy()
    return fade_out(x, 0.005)


def fx_sweep(key, dur, up):
    t = tt(dur)
    n = len(t)
    u = t / dur if up else 1 - t / dur
    chans = []
    for c in range(2):
        fc = 250.0 * (9000.0 / 250.0) ** u * (1.08 if c else 1.0)
        nz = rng_for(f"{key}:{c}").standard_normal(n)
        chans.append(svf(nz, fc, q=5.0, mode="bp"))
    x = np.vstack(chans) * np.sin(np.pi * t / dur) ** 1.5
    return fade_out(x, 0.01)


def fx_laser(key, dur=0.5):
    t = tt(dur)
    f = (150.0 + 3800.0 * np.exp(-t / 0.05)) * (1 + 0.05 * np.sin(2 * np.pi * 30.0 * t))
    x = lp(saw(f, len(t)), 12000.0) * np.exp(-t / 0.12)
    return fade_out(st(x), 0.01)


FX = [
    ("riser_noise_2s", "riser", "White-noise riser, 2 s, lowpass sweeping up 150 Hz to 14 kHz",
     lambda k: fx_riser(k, 2.0)),
    ("riser_noise_4s", "riser", "White-noise riser, 4 s", lambda k: fx_riser(k, 4.0)),
    ("riser_noise_8s", "riser", "White-noise riser, 8 s", lambda k: fx_riser(k, 8.0)),
    ("downlifter_noise_2s", "downlifter", "White-noise downlifter, 2 s, lowpass sweeping down",
     lambda k: fx_downlifter(k, 2.0)),
    ("downlifter_noise_4s", "downlifter", "White-noise downlifter, 4 s", lambda k: fx_downlifter(k, 4.0)),
    ("impact_boom", "impact", "Impact boom: sub pitch drop with a noise hit and a dark synthetic room",
     lambda k: fx_impact_boom(k)),
    ("impact_hit", "impact", "Impact hit: brighter noise hit over a short sub, bigger room",
     lambda k: fx_impact_hit(k)),
    ("sub_drop", "impact", "Sub drop: sine gliding 150 Hz down to 30 Hz", lambda k: fx_sub_drop(k)),
    ("reverse_crash", "reverse", "Reversed synthesized crash, swelling into the downbeat",
     lambda k: fx_reverse_crash(k)),
    ("sweep_up", "sweep", "Band-pass noise sweep up, 3 s whoosh", lambda k: fx_sweep(k, 3.0, True)),
    ("sweep_down", "sweep", "Band-pass noise sweep down, 3 s whoosh", lambda k: fx_sweep(k, 3.0, False)),
    ("laser_zap", "zap", "Laser zap: saw diving from about 4 kHz with a fast wobble", lambda k: fx_laser(k)),
]


# ------------------------------------------------------------------- output
def to_output(x):
    """FS stereo float -> SR stereo float: decimate, block DC, short end fade."""
    y = signal.resample_poly(np.atleast_2d(x), 1, OS, axis=-1)
    y = signal.sosfilt(DC_SOS, y, axis=-1)
    y = fade_out(y, 0.003, rate=SR)
    if not np.all(np.isfinite(y)):
        raise RuntimeError("non-finite samples")
    return y


def write_wav(path, y, key):
    rng = rng_for("dither:" + key)
    d = rng.random(y.shape) - rng.random(y.shape)      # TPDF, +-1 LSB
    q = np.clip(np.round(y * 32767.0 + d), -32768, 32767).astype("<i2")
    with wave.open(path, "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(q.T.tobytes())
    peak = int(np.max(np.abs(q.astype(np.int32))))
    return q.shape[1] / SR, 20 * np.log10(max(peak, 1) / 32768.0)


def rms_db(y, a, b):
    seg = y[:, int(a * SR): int(b * SR)]
    return 10 * np.log10(np.mean(seg ** 2) + 1e-20)


RMS_WIN = {"pad": (1.0, 3.0)}   # pad has a 0.9 s attack; others use the first second


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    out = sys.argv[1]
    for d in ("drums", "instruments", "fx"):
        os.makedirs(os.path.join(out, d), exist_ok=True)
    rows = []

    def one_shot(folder, stem, kind, desc, build, category):
        y = to_output(build(stem))
        if kind not in ("riser", "reverse"):
            y = fade_out(y, min(max(0.1 * y.shape[1] / SR, 0.02), 0.3), rate=SR)
        y = y * (PEAK / np.max(np.abs(y)))
        rel = f"{folder}/{stem}.wav"
        dur, pk = write_wav(os.path.join(out, rel), y, stem)
        rows.append(dict(file=rel, category=category, kind=kind, midi_note="", note_name="",
                         duration_s=f"{dur:.3f}", peak_dbfs=f"{pk:.2f}", description=desc, license=LICENSE))
        print(f"  {rel}  {dur:.2f}s  {pk:.2f} dBFS", flush=True)

    print("drums", flush=True)
    for stem, kind, desc, build in DRUMS:
        one_shot("drums", stem, kind, desc, build, "drums")
    with open(os.path.join(out, "drums", "drum_kit_gm.sfz"), "w") as f:
        f.write("// GM drum map for the generated drums (gen_edm.py). Original synthesis, CC0.\n")
        f.write("<group> loop_mode=one_shot\n")
        for note, stem, gm in GM_KIT:
            extra = ""
            if stem.startswith("hat_closed") or stem == "hat_pedal":
                extra = " group=1"
            elif stem.startswith("hat_open"):
                extra = " group=2 off_by=1"
            f.write(f"<region> sample={stem}.wav lokey={note} hikey={note} pitch_keycenter={note}{extra}"
                    f"  // {gm}\n")

    print("instruments", flush=True)
    inst_info = []
    for name, lo, hi, dur, rel_t, build, desc in INSTRUMENTS:
        notes = list(range(lo, hi + 1, STEP))
        ys = {m: to_output(build(m, dur, f"{name}:{m}")) for m in notes}
        a, b = RMS_WIN.get(name, (0.0, 1.0))
        rms = {m: rms_db(y, a, b) for m, y in ys.items()}
        spread = max(rms.values()) - min(rms.values())
        equalized = False
        if spread > 3.0:   # even out per-note level, then one common gain below
            med = float(np.median(list(rms.values())))
            ys = {m: y * 10 ** ((med - rms[m]) / 20) for m, y in ys.items()}
            equalized = True
        gain = PEAK / max(np.max(np.abs(y)) for y in ys.values())
        os.makedirs(os.path.join(out, "instruments", name), exist_ok=True)
        regions = []
        for i, m in enumerate(notes):
            stem = f"{name}_n{m:03d}_{note_name(m)}"
            rel = f"instruments/{name}/{stem}.wav"
            d, pk = write_wav(os.path.join(out, rel), ys[m] * gain, stem)
            rows.append(dict(file=rel, category="instrument", kind=name, midi_note=str(m),
                             note_name=note_name(m), duration_s=f"{d:.3f}", peak_dbfs=f"{pk:.2f}",
                             description=desc, license=LICENSE))
            regions.append((f"{name}/{stem}.wav", m - 1, m + 1, m))
        with open(os.path.join(out, "instruments", f"{name}.sfz"), "w") as f:
            f.write(f"// {name}: {desc}.\n// Generated by gen_edm.py (original synthesis, CC0). "
                    f"One sample every {STEP} semitones, C4 = MIDI 60.\n")
            f.write(f"<global> ampeg_release={rel_t}\n")
            for sample, lk, hk, kc in regions:
                f.write(f"<region> sample={sample} lokey={lk} hikey={hk} pitch_keycenter={kc}\n")
        inst_info.append((name, lo - 1, hi + 1, len(notes), dur, rel_t, desc, equalized))
        print(f"  {name}: {len(notes)} notes, RMS spread {spread:.2f} dB"
              f"{' (equalized)' if equalized else ''}", flush=True)

    print("fx", flush=True)
    for stem, kind, desc, build in FX:
        one_shot("fx", stem, kind, desc, build, "fx")

    cols = ["file", "category", "kind", "midi_note", "note_name", "duration_s", "peak_dbfs", "description", "license"]
    with open(os.path.join(out, "manifest.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=cols)
        w.writeheader()
        w.writerows(rows)

    write_readme(out, rows, inst_info)
    me = os.path.abspath(__file__)
    dst = os.path.join(out, "gen_edm.py")
    if not (os.path.exists(dst) and os.path.samefile(me, dst)):
        shutil.copyfile(me, dst)
    print(f"done: {len(rows)} WAV files", flush=True)


def write_readme(out, rows, inst_info):
    cnt = {c: sum(1 for r in rows if r["category"] == c) for c in ("drums", "instrument", "fx")}
    secs = sum(float(r["duration_s"]) for r in rows)
    L = []
    L.append("# Generated EDM sample pack\n")
    L.append("Original electronic sounds made entirely by `gen_edm.py` from oscillators, seeded white noise "
             "and filters. No recorded samples, presets, sample packs or other third-party audio were used, "
             "so there is nothing upstream to license or credit.\n")
    L.append(f"{len(rows)} WAV files ({cnt['drums']} drums, {cnt['instrument']} instrument notes, "
             f"{cnt['fx']} FX), {secs / 60:.1f} minutes of audio. Every file is 44.1 kHz, 16-bit PCM, "
             "stereo, with TPDF dither.\n")
    L.append("## Layout\n")
    L.append("| Path | What |\n|---|---|")
    L.append("| `drums/*.wav` | One-shot drums, each peak-normalized to -1 dBFS |")
    L.append("| `drums/drum_kit_gm.sfz` | The drums mapped to General MIDI drum notes (one-shot, hats choke) |")
    L.append("| `instruments/<name>.sfz` | SFZ map for each melodic instrument; load it in any SFZ player |")
    L.append("| `instruments/<name>/<name>_nNNN_<note>.wav` | One sample every 3 semitones; NNN is the MIDI note |")
    L.append("| `fx/*.wav` | Risers, downlifters, impacts, sweeps, zaps; each peak-normalized to -1 dBFS |")
    L.append("| `manifest.csv` | One row per WAV: category, kind, MIDI note, duration, peak level, description, license |")
    L.append("| `gen_edm.py` | The generator that made all of this |\n")
    evened = [i[0] for i in inst_info if i[7]]
    L.append("Note names use C4 = MIDI 60 and `s` for sharp (`fs3` = F#3 = MIDI 54). Each melodic "
             "instrument is scaled by one common gain (its loudest note at -1 dBFS), so notes keep their "
             "relative level and play evenly across the keyboard"
             + (f"; where notes first differed by more than 3 dB ({', '.join(evened)}), each note was "
                "evened to the instrument's median level before that gain" if evened else "")
             + ". Each SFZ region covers its sample's note and the semitone either side, so a player "
             "shifts pitch by at most one semitone.\n")
    L.append("## Melodic instruments\n")
    L.append("| SFZ | Key range (MIDI) | Samples | Length | Release | Sound |\n|---|---|---|---|---|---|")
    for name, lk, hk, nn, dur, rel_t, desc, _ in inst_info:
        L.append(f"| `instruments/{name}.sfz` | {lk}-{hk} ({note_name(lk).upper()}-{note_name(hk).upper()}) "
                 f"| {nn} | {dur:g} s | {rel_t:g} s | {desc} |")
    L.append("\n## Drums\n")
    L.append("| File | Kind | Sound |\n|---|---|---|")
    for r in rows:
        if r["category"] == "drums":
            L.append(f"| `{r['file']}` | {r['kind']} | {r['description']} |")
    L.append("\nGM kit (`drums/drum_kit_gm.sfz`): " + ", ".join(f"{n} {gm} = `{s}`" for n, s, gm in GM_KIT) + ".\n")
    L.append("## FX\n")
    L.append("| File | Length | Sound |\n|---|---|---|")
    for r in rows:
        if r["category"] == "fx":
            L.append(f"| `{r['file']}` | {float(r['duration_s']):g} s | {r['description']} |")
    L.append("\n## How the sounds were made\n")
    L.append("Everything is synthesized at 88.2 kHz and decimated to 44.1 kHz, which keeps aliasing far below "
             "audibility. Saws use PolyBLEP; the metallic squares are additive (odd harmonics only, up to 20 kHz).\n")
    L.append("- **Kicks:** a sine whose pitch falls exponentially (for example 230 Hz to 55 Hz), an amplitude "
             "decay, a 2-3 ms high-passed noise click and tanh saturation.")
    L.append("- **Snares:** one or two sine tones with a short pitch drop, plus band-passed white noise with "
             "its own decay; some are driven, one gets a short synthetic room.")
    L.append("- **Claps:** several short band-passed noise bursts about 10 ms apart, the last with a longer tail.")
    L.append("- **Hats and cymbals:** six inharmonic square oscillators (205-800 Hz, the classic 808 set, "
             "scaled per sound) plus noise, high-passed, with short or long decays; the ride adds bell partials.")
    L.append("- **Cowbell, rim, clave, toms, percs:** the matching analog-drum recipes (two band-passed squares; "
             "fast sine pings; pitched sines with a drop; FM blips and sine sweeps).")
    L.append("- **Basses:** sine with saturation (808), clean sine (sub), two detuned saws plus a sine through a "
             "24 dB lowpass (reese), saw through a resonant state-variable filter with a decaying cutoff (acid).")
    L.append("- **Lead, pluck, pad:** detuned saw stacks spread in stereo; the pluck's filter closes fast, "
             "the pad has a 0.9 s attack and a 1.5 s release.")
    L.append("- **FM bell/keys:** 2-operator phase modulation at a 1:3 ratio with a decaying index.")
    L.append("- **Organ stab:** additive harmonics 1, 2, 3, 4, 6, 8 (drawbar style) with a noise key click.")
    L.append("- **FX:** white noise through a swept state-variable filter (risers, downlifters, sweeps), "
             "sine pitch drops with noise and a synthetic reverb (impacts), a reversed synthesized crash, "
             "and a diving saw (laser).")
    L.append("- **Reverb** where used is a convolution with seeded, exponentially decaying noise, "
             "not a recorded room.\n")
    L.append("## License\n")
    L.append("These sounds were synthesized from scratch by `gen_edm.py` and contain no third-party material. "
             "The asset-pack owner dedicates them to the public domain under "
             "[CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/): use, change and "
             "redistribute them for any purpose, with no attribution needed.\n")
    L.append("## Regenerate\n")
    L.append("```sh\npython gen_edm.py OUT_DIR\n```\n")
    L.append("Needs Python 3 with numpy and scipy (built with numpy 2.5.5 and scipy 1.18.1). Every random "
             "source is seeded from the sound's name, so the same versions rebuild the same audio.\n")
    with open(os.path.join(out, "README.md"), "w", encoding="utf-8") as f:
        f.write("\n".join(L))


if __name__ == "__main__":
    main()
