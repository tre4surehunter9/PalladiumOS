// Copyright (c) 2026 tre4surehunter9
//! Builtin commands: the ones that must run inside the shell (cd, exit,
//! variables, control flow) plus test/[ and read.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use userlib::*;

use crate::shell::{Shell, Var};
use crate::shell_status;

pub const BUILTINS: &[&str] = &[
    ".", ":", "[", "alias", "bg", "break", "cd", "command", "continue", "eval", "exec", "exit", "export", "false", "fg", "help", "jobs",
    "kill", "local", "pwd", "read", "return", "run", "script", "set", "shift", "source", "test", "trap", "true", "type",
    "unalias", "unset", "wait",
];

pub fn is_builtin(name: &str) -> bool {
    BUILTINS.contains(&name)
}

impl Shell {
    pub fn builtin(&mut self, args: &[String]) -> i32 {
        let arg = |i: usize| args.get(i).map(String::as_str);
        // A numeric argument (for exit/return/break/...), or Err after printing.
        let number = |i: usize, default: i64| -> Result<i64, ()> {
            match args.get(i) {
                None => Ok(default),
                Some(s) => s.parse::<i64>().map_err(|_| {
                    eprintln!("sh: {}: {}: numeric argument required", args[0], s);
                }),
            }
        };
        match args[0].as_str() {
            "true" | ":" => 0,
            "false" => 1,
            "cd" => {
                let home = self.get("HOME");
                let target = arg(1).unwrap_or(&home);
                let r = chdir(target);
                if r < 0 {
                    eprintln!("sh: cd: {}: {}", target, strerror(-r));
                    return 1;
                }
                let pwd = crate::cwd();
                self.set("PWD", pwd);
                0
            }
            "pwd" => {
                println!("{}", crate::cwd());
                0
            }
            "exit" => {
                let code = match number(1, self.status as i64) {
                    Ok(n) => (n & 0xff) as i32,
                    Err(()) => 2,
                };
                self.exit_requested = Some(code);
                code
            }
            "return" => {
                if self.function_depth == 0 {
                    eprintln!("sh: return: can only be used in a function or sourced script");
                    return 1;
                }
                let code = match number(1, self.status as i64) {
                    Ok(n) => (n & 0xff) as i32,
                    Err(()) => 2,
                };
                self.returning = true;
                code
            }
            "break" | "continue" => {
                let Ok(n) = number(1, 1) else { return 1 };
                if n < 1 {
                    eprintln!("sh: {}: loop count must be at least 1", args[0]);
                    return 1;
                }
                if self.loop_depth == 0 {
                    eprintln!("sh: {}: only meaningful in a loop", args[0]);
                    return 0;
                }
                let n = (n as usize).min(self.loop_depth);
                if args[0] == "break" {
                    self.breaking = n;
                } else {
                    self.continuing = n;
                }
                0
            }
            "shift" => {
                let Ok(n) = number(1, 1) else { return 1 };
                let n = n.max(0) as usize;
                if n > self.params.len() - 1 {
                    eprintln!("sh: shift: can't shift that many");
                    return 1;
                }
                self.params.drain(1..1 + n);
                0
            }
            "alias" => {
                // 'text' with ' written as '\''
                let quote = |v: &str| alloc::format!("'{}'", v.replace('\'', "'\\''"));
                if args.len() == 1 {
                    crate::parse::ALIASES.with(|a| {
                        for (k, v) in a.iter() {
                            println!("alias {}={}", k, quote(v));
                        }
                    });
                    return 0;
                }
                let mut status = 0;
                for a in &args[1..] {
                    match a.split_once('=') {
                        Some((name, value)) => {
                            if name.is_empty() || name.contains(|c: char| matches!(c, '/' | '$' | '`' | '\'' | '"' | '\\') || c.is_whitespace()) {
                                eprintln!("sh: alias: {}: invalid alias name", name);
                                status = 1;
                                continue;
                            }
                            crate::parse::ALIASES.with(|t| t.insert(name.to_string(), value.to_string()));
                        }
                        None => match crate::parse::ALIASES.with(|t| t.get(a.as_str()).cloned()) {
                            Some(v) => println!("alias {}={}", a, quote(&v)),
                            None => {
                                eprintln!("sh: alias: {}: not found", a);
                                status = 1;
                            }
                        },
                    }
                }
                status
            }
            "unalias" => {
                if arg(1) == Some("-a") {
                    crate::parse::ALIASES.with(|t| t.clear());
                    return 0;
                }
                if args.len() == 1 {
                    eprintln!("sh: unalias: usage: unalias NAME... or unalias -a");
                    return 2;
                }
                let mut status = 0;
                for a in &args[1..] {
                    if crate::parse::ALIASES.with(|t| t.remove(a.as_str())).is_none() {
                        eprintln!("sh: unalias: {}: not found", a);
                        status = 1;
                    }
                }
                status
            }
            "local" => {
                if self.locals.is_empty() {
                    eprintln!("sh: local: can only be used in a function");
                    return 1;
                }
                let mut status = 0;
                for a in &args[1..] {
                    let (name, value) = match a.split_once('=') {
                        Some((n, v)) => (n, Some(v.to_string())),
                        None => (a.as_str(), None),
                    };
                    if !crate::lex::is_name(name) {
                        eprintln!("sh: local: '{}': not a valid name", name);
                        status = 1;
                        continue;
                    }
                    // Its value outside, kept once per call; without a
                    // value it keeps the current one (like dash).
                    let saved = self.vars.get(name).cloned();
                    let frame = self.locals.last_mut().unwrap();
                    if !frame.iter().any(|(n, _)| n == name) {
                        frame.push((name.to_string(), saved));
                    }
                    if let Some(v) = value {
                        self.set(name, v);
                    }
                }
                status
            }
            "export" => {
                if args.len() == 1 {
                    for (k, v) in self.vars.iter().filter(|(_, v)| v.exported) {
                        println!("export {}={}", k, v.value);
                    }
                }
                for a in &args[1..] {
                    let (name, value) = match a.split_once('=') {
                        Some((n, v)) => (n, Some(v.to_string())),
                        None => (a.as_str(), None),
                    };
                    let value = value.unwrap_or_else(|| self.get(name));
                    self.vars.insert(name.to_string(), Var { value, exported: true });
                }
                0
            }
            "unset" => {
                for a in &args[1..] {
                    if a == "-f" {
                        continue;
                    }
                    if args.get(1).map(String::as_str) == Some("-f") {
                        self.functions.remove(a.as_str());
                    } else {
                        self.vars.remove(a.as_str());
                    }
                }
                0
            }
            "set" => {
                // set -e / -x / +e / +x (and combinations like -ex)
                let mut i = 1;
                while let Some(opt) = args.get(i).filter(|a| (a.starts_with('-') || a.starts_with('+')) && a.len() > 1 && *a != "--") {
                    let on = opt.starts_with('-');
                    for c in opt[1..].chars() {
                        match c {
                            'e' => self.errexit = on,
                            'x' => self.xtrace = on,
                            'u' | 'v' | 'f' | 'C' => {} // accepted, not implemented
                            _ => {
                                eprintln!("sh: set: -{}: invalid option", c);
                                return 2;
                            }
                        }
                    }
                    i += 1;
                }
                if i > 1 && args.get(i).map(String::as_str) != Some("--") {
                    return 0;
                }
                if args.get(i).map(String::as_str) == Some("--") {
                    let name = self.params[0].clone();
                    self.params = core::iter::once(name).chain(args[i + 1..].iter().cloned()).collect();
                    return 0;
                }
                if args.get(1).map(String::as_str) == Some("--") {
                    // set -- a b c: replace the positional parameters
                    let name = self.params[0].clone();
                    self.params = core::iter::once(name).chain(args[2..].iter().cloned()).collect();
                    return 0;
                }
                for (k, v) in &self.vars {
                    println!("{}={}", k, v.value);
                }
                0
            }
            "read" => self.read_builtin(&args[1..]),
            "test" => test(&args[1..]),
            "[" => {
                if args.last().map(String::as_str) != Some("]") {
                    eprintln!("sh: [: missing ']'");
                    return 2;
                }
                test(&args[1..args.len() - 1])
            }
            "eval" => {
                let text = args[1..].join(" ");
                self.run_text(&text);
                self.status
            }
            "." | "source" => {
                let Some(file) = arg(1) else {
                    eprintln!("sh: {}: filename argument required", args[0]);
                    return 2;
                };
                match crate::read_file(file) {
                    Ok(text) => {
                        // `return` is allowed in a sourced file.
                        self.function_depth += 1;
                        self.run_text(&text);
                        self.function_depth -= 1;
                        self.returning = false;
                        self.status
                    }
                    Err(e) => {
                        eprintln!("sh: {}: {}", file, strerror(-e));
                        1
                    }
                }
            }
            // command -v / -V NAME...: what each name is (POSIX). (command
            // NAME ARGS, which runs it skipping functions, is in run_simple.)
            "command" => {
                let mut i = 1;
                let mut verbose = false;
                while let Some(a) = arg(i) {
                    match a {
                        "-p" | "-v" => {}
                        "-V" => verbose = true,
                        "--" => {
                            i += 1;
                            break;
                        }
                        _ => break,
                    }
                    i += 1;
                }
                let mut status = 0;
                for name in &args[i..] {
                    let alias = crate::parse::ALIASES.with(|t| t.get(name.as_str()).cloned());
                    if let Some(v) = alias {
                        if verbose { println!("{} is an alias for {}", name, v) } else { println!("alias {}='{}'", name, v) }
                    } else if self.functions.contains_key(name.as_str()) {
                        if verbose { println!("{} is a function", name) } else { println!("{}", name) }
                    } else if is_builtin(name) {
                        if verbose { println!("{} is a shell builtin", name) } else { println!("{}", name) }
                    } else if let Some(path) = self.find_program(name) {
                        if verbose { println!("{} is {}", name, path) } else { println!("{}", path) }
                    } else {
                        if verbose {
                            eprintln!("sh: command: {}: not found", name);
                        }
                        status = 1;
                    }
                }
                status
            }
            "type" => {
                let mut status = 0;
                for name in &args[1..] {
                    if let Some(v) = crate::parse::ALIASES.with(|t| t.get(name.as_str()).cloned()) {
                        println!("{} is an alias for {}", name, v);
                    } else if self.functions.contains_key(name.as_str()) {
                        println!("{} is a function", name);
                    } else if is_builtin(name) {
                        println!("{} is a shell builtin", name);
                    } else if let Some(path) = self.find_program(name) {
                        println!("{} is {}", name, path);
                    } else {
                        eprintln!("sh: type: {}: not found", name);
                        status = 1;
                    }
                }
                status
            }
            "jobs" => {
                self.reap_jobs();
                let long = args.get(1).map(String::as_str) == Some("-l");
                let count = self.jobs.len();
                for (i, job) in self.jobs.iter().enumerate() {
                    let mark = if i + 1 == count { '+' } else if i + 2 == count { '-' } else { ' ' };
                    let state = if job.stopped { "Stopped" } else { "Running" };
                    if long {
                        println!("[{}]{} {} {:<22} {}", i + 1, mark, job.pgid, state, job.text);
                    } else {
                        println!("[{}]{}  {:<22} {}", i + 1, mark, state, job.text);
                    }
                }
                0
            }
            "fg" | "bg" => self.fg_bg(args),
            "trap" => self.trap_builtin(args),
            "wait" => {
                // Wait for the running jobs (stopped ones would never finish).
                let mut status = 0;
                let mut last = 0;
                let (running, stopped): (Vec<_>, Vec<_>) = core::mem::take(&mut self.jobs).into_iter().partition(|j| !j.stopped);
                self.jobs = stopped;
                for job in running {
                    for pid in job.pids {
                        if waitpid(pid, &mut status, 0) == pid as isize {
                            last = shell_status(status);
                        }
                    }
                }
                last
            }
            "kill" => self.kill_builtin(args),
            // Kernel-shell compatibility: `run prog args` and `script file`.
            "run" | "script" => {
                if args.len() < 2 {
                    eprintln!("usage: {} <{}> [args...]", args[0], if args[0] == "run" { "program" } else { "file" });
                    return 2;
                }
                let mut words: Vec<String> = Vec::new();
                if args[0] == "script" {
                    words.push("sh".into());
                }
                words.extend(args[1..].iter().cloned());
                let cmd = crate::parse::Cmd::Simple(crate::parse::Simple {
                    words: words.into_iter().map(|w| alloc::vec![crate::lex::Part::Quoted(w)]).collect(),
                    ..Default::default()
                });
                self.run_cmd(&cmd);
                self.status
            }
            "help" => crate::help::help(args),
            _ => 127,
        }
    }

    /// read [-r] [NAME...]: read a line from standard input into variables
    /// (split on whitespace; the last name gets the rest). Status 1 at
    /// end of input.
    fn read_builtin(&mut self, args: &[String]) -> i32 {
        let names: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "-r").collect();
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        let mut got_newline = false;
        // One byte at a time, so nothing after the line is consumed.
        loop {
            let n = read(STDIN, &mut byte);
            if n <= 0 {
                break;
            }
            if byte[0] == b'\n' {
                got_newline = true;
                break;
            }
            line.push(byte[0]);
        }
        let text = String::from_utf8_lossy(&line).into_owned();
        let names = if names.is_empty() { alloc::vec!["REPLY"] } else { names };
        let mut rest = text.trim_start();
        for (i, name) in names.iter().enumerate() {
            if i + 1 == names.len() {
                self.set(name, rest.trim_end().to_string());
            } else {
                let (word, after) = match rest.find(|c: char| c.is_ascii_whitespace()) {
                    Some(at) => (&rest[..at], rest[at..].trim_start()),
                    None => (rest, ""),
                };
                self.set(name, word.to_string());
                rest = after;
            }
        }
        if got_newline || !line.is_empty() { 0 } else { 1 }
    }

    /// kill [-SIGNAL] PID|%JOB... (a builtin, so it understands job numbers)
    fn kill_builtin(&mut self, args: &[String]) -> i32 {
        let mut sig = SIGTERM;
        let mut rest = &args[1..];
        if let Some(first) = rest.first() {
            if first == "-l" {
                for (n, name) in SIGNAL_NAMES {
                    println!("{:2}) SIG{}", n, name);
                }
                return 0;
            }
            if first == "--" {
                rest = &rest[1..];
            } else if let Some(spec) = first.strip_prefix('-') {
                let name = spec.strip_prefix("SIG").unwrap_or(spec);
                let parsed = spec.parse::<i32>().ok().or_else(|| {
                    SIGNAL_NAMES.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(n, _)| *n)
                });
                match parsed {
                    Some(s) => sig = s,
                    None => {
                        eprintln!("sh: kill: {}: invalid signal", spec);
                        return 1;
                    }
                }
                rest = &rest[1..];
            }
        }
        if rest.is_empty() {
            eprintln!("usage: kill [-SIGNAL] PID|%JOB...");
            return 2;
        }
        let mut status = 0;
        for target in rest {
            // %N is job N from `jobs`; a job is its own process group.
            let pid = match target.strip_prefix('%') {
                Some(n) => match self.job_index(n).and_then(|i| self.jobs.get(i)) {
                    // With job control (interactive) each job is a process
                    // group; without it, signal the job's process.
                    Some(job) if self.interactive => {
                        if job.stopped && sig != SIGCONT && sig != SIGSTOP && sig != SIGTSTP {
                            let pgid = job.pgid;
                            let r = kill(-pgid, sig);
                            kill(-pgid, SIGCONT); // so it acts on the signal now
                            if r < 0 {
                                eprintln!("sh: kill: ({}) - {}", target, strerror(-r));
                                status = 1;
                            }
                            continue;
                        }
                        -job.pgid
                    }
                    Some(job) => job.pgid,
                    None => {
                        eprintln!("sh: kill: {}: no such job", target);
                        status = 1;
                        continue;
                    }
                },
                None => match target.parse::<i32>() {
                    Ok(pid) => pid,
                    Err(_) => {
                        eprintln!("sh: kill: {}: arguments must be process or job IDs", target);
                        status = 1;
                        continue;
                    }
                },
            };
            let r = kill(pid, sig);
            if r < 0 {
                eprintln!("sh: kill: ({}) - {}", target, strerror(-r));
                status = 1;
            }
        }
        status
    }
}

// ---------------------------------------------------------------- test / [

/// test EXPRESSION: 0 if true, 1 if false, 2 on error.
pub fn test(args: &[String]) -> i32 {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if args.is_empty() {
        return 1;
    }
    let mut t = Test { args: &args, i: 0 };
    match t.or() {
        Ok(v) if t.i == args.len() => (!v) as i32,
        Ok(_) => {
            eprintln!("sh: test: unexpected argument '{}'", args[t.i]);
            2
        }
        Err(e) => {
            eprintln!("sh: test: {}", e);
            2
        }
    }
}

struct Test<'a> {
    args: &'a [&'a str],
    i: usize,
}

const BINARY: &[&str] = &["=", "==", "!=", "<", ">", "-eq", "-ne", "-lt", "-le", "-gt", "-ge", "-nt", "-ot", "-ef"];
const UNARY: &[&str] = &[
    "-e", "-f", "-d", "-c", "-b", "-p", "-S", "-s", "-r", "-w", "-x", "-z", "-n", "-L", "-h", "-u", "-g", "-k", "-O", "-G", "-t",
];

impl<'a> Test<'a> {
    fn peek(&self, n: usize) -> Option<&'a str> {
        self.args.get(self.i + n).copied()
    }

    fn or(&mut self) -> Result<bool, String> {
        let mut v = self.and()?;
        while self.peek(0) == Some("-o") {
            self.i += 1;
            let r = self.and()?;
            v = v || r;
        }
        Ok(v)
    }

    fn and(&mut self) -> Result<bool, String> {
        let mut v = self.not()?;
        while self.peek(0) == Some("-a") {
            self.i += 1;
            let r = self.not()?;
            v = v && r;
        }
        Ok(v)
    }

    fn not(&mut self) -> Result<bool, String> {
        // "!" is negation unless it's being compared ([ ! = x ]).
        if self.peek(0) == Some("!") && !self.peek(1).is_some_and(|op| BINARY.contains(&op)) {
            self.i += 1;
            return Ok(!self.not()?);
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<bool, String> {
        let Some(a) = self.peek(0) else { return Err("argument expected".into()) };
        // binary: ARG OP ARG
        if let (Some(op), Some(b)) = (self.peek(1), self.peek(2)) {
            if BINARY.contains(&op) {
                self.i += 3;
                return binary(a, op, b);
            }
        }
        if a == "(" {
            self.i += 1;
            let v = self.or()?;
            if self.peek(0) != Some(")") {
                return Err("missing ')'".into());
            }
            self.i += 1;
            return Ok(v);
        }
        // unary: -f FILE, -z STRING, ...
        if UNARY.contains(&a) {
            if let Some(operand) = self.peek(1) {
                self.i += 2;
                return Ok(unary(a, operand));
            }
        }
        // a lone string: true if non-empty
        self.i += 1;
        Ok(!a.is_empty())
    }
}

fn unary(op: &str, s: &str) -> bool {
    match op {
        "-z" => s.is_empty(),
        "-n" => !s.is_empty(),
        "-L" | "-h" => lstat(s).is_ok_and(|st| st.is_symlink()),
        "-x" => access(s, X_OK) == 0,
        // -t FD: a terminal.
        "-t" => s.trim().parse::<i32>().is_ok_and(isatty),
        _ => match stat(s) {
            Err(_) => false,
            Ok(st) => match op {
                "-f" => st.is_file(),
                "-d" => st.is_dir(),
                "-c" => st.st_mode & S_IFMT == S_IFCHR, // character device (/dev/null...)
                "-b" => st.st_mode & S_IFMT == 0o060000, // block device
                "-p" => st.st_mode & S_IFMT == S_IFIFO,  // named pipe
                "-S" => st.st_mode & S_IFMT == S_IFSOCK, // socket
                "-u" => st.st_mode & 0o4000 != 0,        // setuid
                "-g" => st.st_mode & 0o2000 != 0,        // setgid
                "-k" => st.st_mode & 0o1000 != 0,        // sticky
                "-O" => st.st_uid == geteuid(),
                "-G" => st.st_gid == getegid() || getgroups().contains(&st.st_gid),
                "-s" => st.st_size > 0,
                "-r" => access(s, R_OK) == 0,
                "-w" => access(s, W_OK) == 0,
                _ => true, // -e
            },
        },
    }
}

fn binary(a: &str, op: &str, b: &str) -> Result<bool, String> {
    match op {
        "=" | "==" => return Ok(a == b),
        "!=" => return Ok(a != b),
        "<" => return Ok(a < b),
        ">" => return Ok(a > b),
        // Files: newer than, older than (a missing one is older than any),
        // the same file (device and inode).
        "-nt" | "-ot" | "-ef" => {
            let (sa, sb) = (stat(a).ok(), stat(b).ok());
            let time = |st: &Stat| (st.st_mtime, st.st_mtime_nsec);
            return Ok(match op {
                "-nt" => match (&sa, &sb) {
                    (Some(x), Some(y)) => time(x) > time(y),
                    (Some(_), None) => true,
                    _ => false,
                },
                "-ot" => match (&sa, &sb) {
                    (Some(x), Some(y)) => time(x) < time(y),
                    (None, Some(_)) => true,
                    _ => false,
                },
                _ => matches!((&sa, &sb), (Some(x), Some(y)) if x.st_dev == y.st_dev && x.st_ino == y.st_ino),
            });
        }
        _ => {}
    }
    let parse = |s: &str| s.trim().parse::<i64>().map_err(|_| alloc::format!("{}: integer expression expected", s));
    let (x, y) = (parse(a)?, parse(b)?);
    Ok(match op {
        "-eq" => x == y,
        "-ne" => x != y,
        "-lt" => x < y,
        "-le" => x <= y,
        "-gt" => x > y,
        _ => x >= y,
    })

}

impl Shell {
    /// %N, N, %+ / %% (the current job) or %- (the previous one) -> index in `jobs`.
    pub fn job_index(&self, spec: &str) -> Option<usize> {
        let spec = spec.strip_prefix('%').unwrap_or(spec);
        let n = self.jobs.len();
        match spec {
            "" | "+" | "%" => n.checked_sub(1),
            "-" => n.checked_sub(2).or(n.checked_sub(1)),
            s => s.parse::<usize>().ok().filter(|&i| i >= 1 && i <= n).map(|i| i - 1),
        }
    }

    /// fg [JOB]: continue a job in the foreground. bg [JOB]: in the background.
    fn fg_bg(&mut self, args: &[String]) -> i32 {
        let name = args[0].as_str();
        if !self.interactive {
            eprintln!("sh: {}: no job control", name);
            return 1;
        }
        self.reap_jobs();
        let Some(i) = self.job_index(args.get(1).map(String::as_str).unwrap_or("%")) else {
            eprintln!("sh: {}: {}: no such job", name, args.get(1).map(String::as_str).unwrap_or("current"));
            return 1;
        };
        if name == "bg" {
            let job = &mut self.jobs[i];
            job.stopped = false;
            println!("[{}]+ {} &", i + 1, job.text);
            kill(-job.pgid, SIGCONT);
            return 0;
        }
        let job = self.jobs.remove(i);
        println!("{}", job.text);
        tcsetpgrp(STDIN, job.pgid); // before continuing it: it may read right away
        kill(-job.pgid, SIGCONT);
        let (status, interrupted) = self.wait_job(job.pgid, job.pids, job.text);
        if interrupted {
            self.interrupted = true;
        }
        shell_status(status)
    }

    /// trap [ACTION SIGNAL...] | trap -l | trap
    fn trap_builtin(&mut self, args: &[String]) -> i32 {
        let rest = &args[1..];
        match rest.first().map(String::as_str) {
            None => {
                for (sig, cmd) in &self.traps {
                    let name = if *sig == 0 { "EXIT".to_string() } else { alloc::format!("SIG{}", signal_name(*sig).unwrap_or("?")) };
                    println!("trap -- '{}' {}", cmd.replace('\'', "'\\''"), name);
                }
                return 0;
            }
            Some("-l") => {
                for (n, name) in SIGNAL_NAMES {
                    println!("{:2}) SIG{}", n, name);
                }
                return 0;
            }
            _ => {}
        }
        let rest = if rest[0] == "--" { &rest[1..] } else { rest };
        // `trap SIGNAL...` (the first word is a signal): reset them.
        let (action, sigs) = if rest.len() == 1 || signal_spec(&rest[0]).is_some_and(|_| rest[0].parse::<u32>().is_ok()) {
            ("-", rest)
        } else {
            (rest[0].as_str(), &rest[1..])
        };
        let mut status = 0;
        for spec in sigs {
            match signal_spec(spec) {
                Some(sig) if sig == SIGKILL || sig == SIGSTOP => {
                    eprintln!("sh: trap: {}: can't be trapped", spec);
                    status = 1;
                }
                Some(sig) => {
                    if self.set_trap(sig, action) < 0 {
                        eprintln!("sh: trap: {}: invalid signal", spec);
                        status = 1;
                    }
                }
                None => {
                    eprintln!("sh: trap: {}: invalid signal specification", spec);
                    status = 1;
                }
            }
        }
        status
    }
}

/// A trap signal: a name (INT, SIGINT), a number, or EXIT / 0.
fn signal_spec(spec: &str) -> Option<i32> {
    if spec.eq_ignore_ascii_case("EXIT") || spec == "0" {
        return Some(0);
    }
    signal_number(spec).filter(|&n| n > 0)
}
