//! Tetration `b^^h`, super-logarithm and super-root; pentation `b^^^h`, penta-logarithm and
//! penta-root.
//!
//! Exact rules cover whole heights; every other value comes from the external `tet` program,
//! called as `tet-line` calls it.

use crate::canon::{add, pow};
use crate::expr::Expr;
use crate::funcs::func;
use crate::num::Num;
use crate::numeric::{self, Ctx, Env, NumErr, bits_for, cpow, digits_for, fmt_real};
use rug::{Complex, Float};
use std::cell::RefCell;
use std::collections::HashMap;
use std::process::{Command, Stdio};

pub const PROGRAM: &str = "tet";
const TOWER_LIMIT: i64 = 64;

/// Whole heights up to which a pentation is written out as tetrations.
const PENTA_LIMIT: i64 = 8;

pub fn is_tet_fn(name: &str) -> bool {
    matches!(name, "tet" | "slog" | "ssrt" | "pen" | "plog" | "proot")
}

pub fn uses_tet(e: &Expr) -> bool {
    e.any(&|x| matches!(x, Expr::Fn(n, a) if is_tet_fn(n) && !(&**n == "tet" && whole_height(&a[1]).is_some())))
}

fn whole_height(h: &Expr) -> Option<i64> {
    h.as_i64().filter(|n| (-1..=TOWER_LIMIT).contains(n))
}

/// `b^^n` for a whole `n` as a number, when the tower stays a number.
fn exact_tower(b: &Num, n: i64) -> Option<Expr> {
    if n == -1 {
        return (!b.is_zero() && !b.is_one()).then(Expr::zero);
    }
    let base = Expr::num(b.clone());
    let mut t = Expr::one();
    for _ in 0..n {
        t = pow(base.clone(), t);
        t.as_num()?;
    }
    Some(t)
}

/// The tower `a^a^a^...` without end: it settles for the bases `e^(t e^(-t))` with `|t| < 1`,
/// and for the real ones from `e^(-e)` to `e^(1/e)`, at `e^t = -W(-ln a)/ln a`.
fn endless_tower(a: &Expr) -> Option<Expr> {
    use crate::canon::{div, neg};
    if a.is_one() {
        return Some(Expr::one());
    }
    if !a.is_const() {
        return None;
    }
    let ln = |x: Expr| func("ln", vec![x]);
    let e = Expr::e;
    let (top, bottom) = (pow(e(), pow(e(), Expr::minus_one())), pow(e(), neg(e())));
    if *a == top {
        return Some(e());
    }
    if *a == bottom {
        return Some(pow(e(), Expr::minus_one()));
    }
    // c^(1/c) for a number c from 1/e to e gives c back
    let fixed = |c: &Expr| {
        let v = numeric::real_value(c, 30)?;
        (v >= Float::with_val(64, -1).exp() && v <= Float::with_val(64, 1).exp()).then(|| c.clone())
    };
    if let Expr::Pow(c, x) = a
        && c.as_rat().is_some()
        && crate::simplify::is_zero(&crate::canon::sub(
            crate::canon::mul(vec![(**c).clone(), (**x).clone()]),
            Expr::one(),
        ))
        && let Some(c) = fixed(c)
    {
        return Some(c);
    }
    if *a == Expr::rat(1, 4) {
        return Some(Expr::half());
    }
    let value = numeric::evalf_digits(a, 30).ok()?;
    let closed = || {
        div(
            neg(func("lambertw", vec![neg(ln(a.clone()))])),
            ln(a.clone()),
        )
    };
    if value.imag().is_zero() {
        let x = value.real();
        let (hi, lo) = (
            numeric::real_value(&top, 30)?,
            numeric::real_value(&bottom, 30)?,
        );
        return if *x > hi {
            Some(Expr::inf())
        } else if *x >= lo {
            Some(closed())
        } else if !x.is_sign_negative() {
            // two values in turn, and no limit
            Some(Expr::undefined())
        } else {
            None
        };
    }
    let w = numeric::evalf_digits(&func("lambertw", vec![neg(ln(a.clone()))]), 30).ok()?;
    (Float::with_val(64, w.abs_ref()) < 1).then(closed)
}

pub fn simplify(name: &str, a: &Expr, b: &Expr) -> Option<Expr> {
    match name {
        "tet" => {
            if b.is_zero() {
                return Some(Expr::one());
            }
            if b.is_one() {
                return Some(a.clone());
            }
            if b.is_inf() {
                return endless_tower(a);
            }
            if let (Some(base), Some(n)) = (a.as_num(), whole_height(b))
                && let Some(t) = exact_tower(base, n)
            {
                return Some(t);
            }
            if let Some(args) = b.fn_args("slog")
                && args[0] == *a
            {
                return Some(args[1].clone());
            }
            // a^^(slog(a, x) + n): n more exponentials (or logarithms) of x
            if let Expr::Add(terms) = b
                && let [first, second] = &terms[..]
                && let Some((n, inner)) = match (first.as_i64(), second.as_i64()) {
                    (Some(n), None) => Some((n, second)),
                    (None, Some(n)) => Some((n, first)),
                    _ => None,
                }
                && n.unsigned_abs() <= 16
                && let Some(args) = inner.fn_args("slog")
                && args[0] == *a
            {
                let mut v = args[1].clone();
                for _ in 0..n.abs() {
                    v = if n > 0 {
                        pow(a.clone(), v)
                    } else {
                        crate::canon::div(func("ln", vec![v]), func("ln", vec![a.clone()]))
                    };
                }
                return Some(v);
            }
            if let Some(args) = a.fn_args("ssrt")
                && args[1] == *b
            {
                return Some(args[0].clone());
            }
            None
        }
        "slog" => {
            if a.is_zero() || a.is_one() {
                return Some(Expr::undefined());
            }
            if b.is_one() {
                return Some(Expr::zero());
            }
            if b == a {
                return Some(Expr::one());
            }
            if b.is_zero() {
                return Some(Expr::minus_one());
            }
            if let Some(args) = b.fn_args("tet")
                && args[0] == *a
            {
                return Some(args[1].clone());
            }
            if let (Some(base), Some(value)) = (a.as_num(), b.as_num()) {
                let mut t = Num::one();
                for n in 0..=TOWER_LIMIT {
                    if t == *value {
                        return Some(Expr::int(n));
                    }
                    if t.bits() > value.bits() + 64 {
                        break;
                    }
                    match pow(Expr::num(base.clone()), Expr::num(t)).as_num() {
                        Some(next) => t = next.clone(),
                        None => break,
                    }
                }
            }
            if let Expr::Pow(base, w) = b
                && **base == *a
            {
                let inner = func("slog", vec![a.clone(), (**w).clone()]);
                if !inner.has_fn("slog") {
                    return Some(add(vec![Expr::one(), inner]));
                }
            }
            None
        }
        "pen" => pentation(a, b),
        "plog" => penta_log(a, b),
        "proot" => penta_root(a, b),
        _ => {
            if b.is_one() {
                return Some(a.clone());
            }
            if b.is_zero() {
                return Some(Expr::undefined());
            }
            // the base of an endless tower with the value a: a^(1/a), when the tower of that
            // base settles at a
            if b.is_inf() && a.is_const() {
                let base = pow(a.clone(), pow(a.clone(), Expr::minus_one()));
                let back = endless_tower(&base)?;
                let same = numeric::is_zero_const(&crate::canon::sub(back, a.clone()));
                return Some(if same == Some(true) {
                    base
                } else {
                    Expr::undefined()
                });
            }
            if let Some(args) = a.fn_args("tet")
                && args[1] == *b
                && args[0].as_rat().is_some_and(|r| *r >= 1)
            {
                return Some(args[0].clone());
            }
            if let (Some(value), Some(n)) = (a.as_num(), whole_height(b).filter(|n| *n >= 1)) {
                if value.is_one() {
                    return Some(Expr::one());
                }
                if value.is_int() && value.is_positive() {
                    for base in 2..=64 {
                        let t = exact_tower(&Num::int(base), n)?;
                        let t = t.as_num()?;
                        if t == value {
                            return Some(Expr::int(base));
                        }
                        if t.re > value.re {
                            break;
                        }
                    }
                }
            }
            None
        }
    }
}

/// `b^^^n` for a number `b` and a whole `n` from -2 on: -1, 0, 1, `b`, and then tetrations
/// of the base, each on top of the last.
fn penta_tower(b: &Expr, n: i64) -> Option<Expr> {
    let plain = b.as_num().is_some_and(|b| !b.is_zero() && !b.is_one());
    match n {
        -2 => plain.then(Expr::minus_one),
        -1 => plain.then(Expr::zero),
        0 => Some(Expr::one()),
        _ if (1..=PENTA_LIMIT).contains(&n) => {
            let mut t = b.clone();
            for _ in 1..n {
                t = func("tet", vec![b.clone(), t]);
            }
            Some(t)
        }
        _ => None,
    }
}

/// `a^^^b`.
fn pentation(a: &Expr, b: &Expr) -> Option<Expr> {
    if b.is_zero() {
        return Some(Expr::one());
    }
    if b.is_one() {
        return Some(a.clone());
    }
    if a.as_num().is_some()
        && let Some(n) = b.as_i64()
        && let Some(t) = penta_tower(a, n)
    {
        return Some(t);
    }
    if let Some(args) = b.fn_args("plog")
        && args[0] == *a
    {
        return Some(args[1].clone());
    }
    // a^^^(plog(a, x) + n): n more tetrations (or super-logarithms) of x
    if let Expr::Add(terms) = b
        && let [first, second] = &terms[..]
        && let Some((n, inner)) = match (first.as_i64(), second.as_i64()) {
            (Some(n), None) => Some((n, second)),
            (None, Some(n)) => Some((n, first)),
            _ => None,
        }
        && n.unsigned_abs() <= 16
        && let Some(args) = inner.fn_args("plog")
        && args[0] == *a
    {
        let mut v = args[1].clone();
        for _ in 0..n.abs() {
            let step = if n > 0 { "tet" } else { "slog" };
            v = func(step, vec![a.clone(), v]);
        }
        return Some(v);
    }
    if let Some(args) = a.fn_args("proot")
        && args[1] == *b
    {
        return Some(args[0].clone());
    }
    None
}

/// `plog(a, b)`: the height `h` with `a^^^h = b`.
fn penta_log(a: &Expr, b: &Expr) -> Option<Expr> {
    if a.is_zero() || a.is_one() {
        return Some(Expr::undefined());
    }
    if b.is_one() {
        return Some(Expr::zero());
    }
    if b == a {
        return Some(Expr::one());
    }
    if b.is_zero() {
        return Some(Expr::minus_one());
    }
    if b.is_minus_one() {
        return Some(Expr::int(-2));
    }
    if let Some(args) = b.fn_args("pen")
        && args[0] == *a
    {
        return Some(args[1].clone());
    }
    if a.as_num().is_some()
        && let Some(value) = b.as_num()
    {
        for n in 2..=PENTA_LIMIT {
            let Some(t) = penta_tower(a, n) else { break };
            let Some(t) = t.as_num() else { break };
            if t == value {
                return Some(Expr::int(n));
            }
            if t.bits() > value.bits() + 64 {
                break;
            }
        }
    }
    if let Some(args) = b.fn_args("tet")
        && args[0] == *a
    {
        let inner = func("plog", vec![a.clone(), args[1].clone()]);
        if !inner.has_fn("plog") {
            return Some(add(vec![Expr::one(), inner]));
        }
    }
    None
}

/// `proot(a, b)`: the base `c` with `c^^^b = a`.
fn penta_root(a: &Expr, b: &Expr) -> Option<Expr> {
    if b.is_one() {
        return Some(a.clone());
    }
    if b.is_zero() {
        return Some(Expr::undefined());
    }
    if let Some(args) = a.fn_args("pen")
        && args[1] == *b
        && args[0].as_rat().is_some_and(|r| *r > 1)
    {
        return Some(args[0].clone());
    }
    if let (Some(value), Some(n)) = (a.as_num(), b.as_i64().filter(|n| *n >= 2)) {
        if value.is_one() {
            return Some(Expr::one());
        }
        if value.is_int() && value.is_positive() {
            for base in 2..=64 {
                let t = penta_tower(&Expr::int(base), n)?;
                let t = t.as_num()?;
                if t == value {
                    return Some(Expr::int(base));
                }
                if t.re > value.re {
                    break;
                }
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Mode {
    Tet,
    Slog,
    Sroot,
    Pen,
    Plog,
    Proot,
}

impl Mode {
    /// The flags of `tet` for the mode, and what its two numbers are.
    fn flags(self) -> (&'static [&'static str], &'static str) {
        match self {
            Mode::Tet => (&["-q"], "base, height"),
            Mode::Slog => (&["-q", "--slog"], "base, value"),
            Mode::Sroot => (&["-q", "--sroot"], "value, height"),
            Mode::Pen => (&["-q", "--pen"], "base, height"),
            Mode::Plog => (&["-q", "--plog"], "base, value"),
            Mode::Proot => (&["-q", "--proot"], "value, height"),
        }
    }
}

type Key = (Mode, Expr, Expr, String);

thread_local! {
    static CACHE: RefCell<HashMap<Key, (u32, Complex)>> = RefCell::new(HashMap::new());
    /// Why `tet` could not be run, when a run of it did not start.
    static MISSING: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Why the program `tet` could not be run, when a run of it did not start since the last
/// `forget_missing`: what was worked out without its values says so.
pub fn missing() -> Option<String> {
    MISSING.with(|m| m.borrow().clone())
}

pub fn forget_missing() {
    MISSING.with(|m| m.borrow_mut().take());
}

fn env_key(a: &Expr, b: &Expr, env: Option<&Env>) -> String {
    let Some(env) = env else { return String::new() };
    let mut names = a.free_syms();
    names.extend(b.free_syms());
    names
        .iter()
        .filter_map(|n| {
            env.get(n)
                .map(|v| format!("{n}={};", v.to_string_radix(32, None)))
        })
        .collect()
}

fn tet_arg(x: &Float, digits: u32) -> String {
    fmt_real(x, digits)
}

fn parse_output(out: &[u8], prec: u32) -> Result<Complex, String> {
    let text = std::str::from_utf8(out).map_err(|_| "tet output is not UTF-8".to_string())?;
    let mut parts = text.split_whitespace();
    let mut number = || -> Result<Float, String> {
        let part = parts.next().ok_or("tet did not return two numbers")?;
        let parsed =
            Float::parse(part).map_err(|_| format!("tet returned `{part}`, not a number"))?;
        let value = Float::with_val(prec, parsed);
        if value.is_finite() {
            Ok(value)
        } else {
            Err("tet returned a value that is not finite".into())
        }
    };
    let value = Complex::with_val(prec, (number()?, number()?));
    if parts.next().is_some() {
        return Err("tet returned unexpected extra output".into());
    }
    Ok(value)
}

#[cfg(not(all(target_os = "freebsd", target_feature = "crt-static")))]
fn command() -> Command {
    Command::new(PROGRAM)
}

/// In a static FreeBSD executable the standard library cannot find `environ` (it asks dlsym, which
/// has nothing to search there: rust-lang/rust#158939) and crashes when it starts a process with the
/// inherited environment. The environment is read here and passed on, and the program is found
/// on PATH here, so that the library needs neither.
#[cfg(all(target_os = "freebsd", target_feature = "crt-static"))]
fn command() -> Command {
    use std::ffi::{CStr, OsString, c_char};
    use std::os::unix::ffi::OsStringExt;
    unsafe extern "C" {
        static environ: *const *const c_char;
    }
    let mut inherited = Vec::new();
    // SAFETY: `environ` is the null-terminated array of the C runtime, and nothing here changes it.
    unsafe {
        let mut entry = environ;
        while !entry.is_null() && !(*entry).is_null() {
            let bytes = CStr::from_ptr(*entry).to_bytes();
            if let Some(at) = bytes.iter().skip(1).position(|b| *b == b'=') {
                let (key, value) = (bytes[..=at].to_vec(), bytes[at + 2..].to_vec());
                inherited.push((OsString::from_vec(key), OsString::from_vec(value)));
            }
            entry = entry.add(1);
        }
    }
    let found = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(PROGRAM))
            .find(|file| file.is_file())
    });
    // a path that does not exist gives the same "not found" as a name that is not on PATH
    let mut command = Command::new(
        found.unwrap_or_else(|| std::path::PathBuf::from(format!("./{PROGRAM}-is-not-on-PATH"))),
    );
    command.env_clear().envs(inherited);
    command
}

fn run_tet(mode: Mode, digits: u32, a: &Complex, b: &Complex) -> Result<Complex, NumErr> {
    let (flags, what) = mode.flags();
    let d = digits + 8;
    crate::trace::step(|| {
        format!(
            "the program tet is run: tet {} {digits} {} {} {} {} ({what}, each as its real and its imaginary part, for {digits} digits)",
            flags.join(" "),
            crate::numeric::fmt_real(a.real(), 12),
            crate::numeric::fmt_real(a.imag(), 12),
            crate::numeric::fmt_real(b.real(), 12),
            crate::numeric::fmt_real(b.imag(), 12)
        )
    });
    let output = command()
        .args(flags)
        .arg(digits.to_string())
        .args([
            tet_arg(a.real(), d),
            tet_arg(a.imag(), d),
            tet_arg(b.real(), d),
            tet_arg(b.imag(), d),
        ])
        .env("SILENT", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            let why = format!("could not run tet: {err}; ensure the tet executable is on PATH");
            MISSING.with(|m| *m.borrow_mut() = Some(why.clone()));
            NumErr::External(why)
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason: String = stderr
            .trim()
            .trim_start_matches("error:")
            .trim()
            .chars()
            .take(300)
            .collect();
        return Err(NumErr::External(if reason.is_empty() {
            format!("tet exited with {}", output.status)
        } else {
            format!("tet: {reason}")
        }));
    }
    let value = parse_output(&output.stdout, bits_for(digits) + 8).map_err(NumErr::External)?;
    crate::trace::step(|| format!("  tet gives {}", crate::trace::number(&value)));
    Ok(value)
}

fn tower(base: &Complex, n: i64, prec: u32) -> Option<Complex> {
    if n == -1 {
        return Some(Complex::new(prec));
    }
    let mut t = Complex::with_val(prec, 1);
    for _ in 0..n {
        t = cpow(base, &t)?;
    }
    Some(t)
}

fn value(
    mode: Mode,
    a: &Expr,
    b: &Expr,
    digits: u32,
    env: Option<&Env>,
) -> Result<Complex, NumErr> {
    let key = (mode, a.clone(), b.clone(), env_key(a, b, env));
    if let Some((_, v)) =
        CACHE.with(|c| c.borrow().get(&key).filter(|(d, _)| *d >= digits).cloned())
    {
        return Ok(v);
    }
    let x = numeric::evalf_digits_env(a, digits + 6, env)?;
    let y = numeric::evalf_digits_env(b, digits + 6, env)?;
    let v = run_tet(mode, digits, &x, &y)?;
    CACHE.with(|c| c.borrow_mut().insert(key, (digits, v.clone())));
    Ok(v)
}

/// The calls of `tet` in an expression whose arguments hold no such call: what a run of the
/// program gives without another run before it.
fn calls(e: &Expr) -> Vec<(Mode, Expr, Expr)> {
    let found = RefCell::new(Vec::<(Mode, Expr, Expr)>::new());
    e.any(&|x| {
        if let Expr::Fn(name, args) = x
            && let Some(mode) = mode_of(name, args)
            && !(mode == Mode::Tet && whole_height(&args[1]).is_some())
            && !args.iter().any(uses_tet)
        {
            let call = (mode, args[0].clone(), args[1].clone());
            if !found.borrow().contains(&call) {
                found.borrow_mut().push(call);
            }
        }
        false
    });
    found.into_inner()
}

/// Before a function is worked out at many places with `bits` bits: the values of `tet`
/// that it will ask for there are fetched at once, as many runs of the program at a time
/// as the machine has processors. The values are those that would be fetched one by one.
/// When the program cannot be run at all, that is the error: nothing can be drawn.
pub fn fetch(f: &Expr, bits: u32, places: impl Iterator<Item = Env>) -> Result<(), String> {
    let found = calls(f);
    if found.is_empty() {
        return Ok(());
    }
    let digits = digits_for(bits) + 2;
    let mut keys = Vec::new();
    let mut jobs = Vec::new();
    let mut asked = std::collections::HashSet::new();
    for env in places {
        for (mode, a, b) in &found {
            let key = (*mode, a.clone(), b.clone(), env_key(a, b, Some(&env)));
            let known = CACHE.with(|c| c.borrow().get(&key).is_some_and(|(d, _)| *d >= digits));
            if known || !asked.insert(key.clone()) {
                continue;
            }
            let (Ok(x), Ok(y)) = (
                numeric::evalf_digits_env(a, digits + 6, Some(&env)),
                numeric::evalf_digits_env(b, digits + 6, Some(&env)),
            ) else {
                continue;
            };
            keys.push(key);
            jobs.push((*mode, x, y));
        }
    }
    // (a program that cannot be run is not asked again for every place)
    let Some((mode, x, y)) = jobs.first() else {
        return Ok(());
    };
    let first = match run_tet(*mode, digits, x, y) {
        Err(NumErr::External(why)) if why.starts_with("could not run") => return Err(why),
        other => other.ok(),
    };
    let next = std::sync::atomic::AtomicUsize::new(1);
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(jobs.len());
    let mut values: Vec<Option<Complex>> = vec![None; jobs.len()];
    values[0] = first;
    std::thread::scope(|scope| {
        let running: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((mode, x, y)) = jobs.get(k) else {
                            break;
                        };
                        mine.push((k, run_tet(*mode, digits, x, y).ok()));
                    }
                    mine
                })
            })
            .collect();
        for worker in running {
            for (k, value) in worker.join().unwrap_or_default() {
                values[k] = value;
            }
        }
    });
    CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        for (key, value) in keys.into_iter().zip(values) {
            if let Some(value) = value {
                cache.insert(key, (digits, value));
            }
        }
    });
    Ok(())
}

fn mode_of(name: &str, args: &[Expr]) -> Option<Mode> {
    match (name, args.len()) {
        ("tet", 2) => Some(Mode::Tet),
        ("slog", 2) => Some(Mode::Slog),
        ("ssrt", 2) => Some(Mode::Sroot),
        ("pen", 2) => Some(Mode::Pen),
        ("plog", 2) => Some(Mode::Plog),
        ("proot", 2) => Some(Mode::Proot),
        _ => None,
    }
}

/// Numeric value of a tetration function inside an evaluation at `cx.prec` bits.
pub fn numeric(name: &str, args: &[Expr], cx: &mut Ctx) -> Option<Result<Complex, NumErr>> {
    let mode = mode_of(name, args)?;
    if mode == Mode::Tet
        && let Some(n) = whole_height(&args[1])
    {
        let sub = Ctx {
            prec: cx.prec,
            env: cx.env,
            max_exp: i64::MIN,
        };
        let base = match cx.env {
            Some(env) => numeric::evalf_env(&args[0], sub.prec, env),
            None => numeric::evalf(&args[0], sub.prec),
        };
        return Some(base.and_then(|b| {
            tower(&b, n, cx.prec)
                .ok_or_else(|| NumErr::Undefined(format!("{}^^{}", args[0], args[1])))
        }));
    }
    let digits = digits_for(cx.prec) + 2;
    Some(value(mode, &args[0], &args[1], digits, cx.env).map(|v| Complex::with_val(cx.prec, v)))
}

/// A tetration function of exact numbers needs one run of `tet` at the digits asked for.
pub fn direct(e: &Expr, digits: u32, env: Option<&Env>) -> Option<Result<Complex, NumErr>> {
    let Expr::Fn(name, args) = e else { return None };
    let mode = mode_of(name, args)?;
    if !args.iter().all(|a| a.as_num().is_some())
        || (mode == Mode::Tet && whole_height(&args[1]).is_some())
    {
        return None;
    }
    Some(value(mode, &args[0], &args[1], digits + 4, env))
}
