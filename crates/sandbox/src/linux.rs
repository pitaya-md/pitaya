//! A filter that the kernel runs for each system call. A call that is not in the list is an error.

use std::{io, mem::offset_of};

use libc::{c_long, c_ulong, seccomp_data, sock_filter, sock_fprog};

const ALLOWED: &[c_long] = &[
    libc::SYS_read,
    libc::SYS_pread64,
    libc::SYS_write,
    libc::SYS_writev,
    libc::SYS_lseek,
    libc::SYS_close,
    libc::SYS_brk,
    libc::SYS_munmap,
    libc::SYS_mremap,
    libc::SYS_madvise,
    libc::SYS_futex,
    libc::SYS_set_robust_list,
    libc::SYS_rseq,
    libc::SYS_sched_getaffinity,
    libc::SYS_sched_yield,
    libc::SYS_gettid,
    libc::SYS_getpid,
    libc::SYS_getrandom,
    libc::SYS_clock_gettime,
    libc::SYS_clock_nanosleep,
    libc::SYS_nanosleep,
    libc::SYS_restart_syscall,
    libc::SYS_sigaltstack,
    libc::SYS_rt_sigaction,
    libc::SYS_rt_sigprocmask,
    libc::SYS_rt_sigreturn,
    libc::SYS_exit,
    libc::SYS_exit_group,
];

#[cfg(target_arch = "x86_64")]
const ARCHITECTURE: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
const ARCHITECTURE: u32 = 0xc000_00b7;

const LOAD: u32 = libc::BPF_LD | libc::BPF_W | libc::BPF_ABS;
const IS: u32 = libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K;
const HAS: u32 = libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K;
const ANSWER: u32 = libc::BPF_RET | libc::BPF_K;

const ALLOW: u32 = libc::SECCOMP_RET_ALLOW;
const REFUSE: u32 = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
/// The C library then starts threads with `clone`, whose flags a filter can see.
const UNKNOWN: u32 = libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32;

pub(crate) fn enter() -> io::Result<()> {
    let mut filter = filter();
    let program = sock_fprog {
        len: u16::try_from(filter.len()).map_err(io::Error::other)?,
        filter: filter.as_mut_ptr(),
    };
    let [on, unused]: [c_ulong; 2] = [1, 0];
    // SAFETY: the call takes numbers only.
    let status = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, on, unused, unused, unused) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    let mode = libc::SECCOMP_SET_MODE_FILTER;
    // SAFETY: `program` names `filter` and its length, and the kernel copies both.
    let status = unsafe { libc::syscall(libc::SYS_seccomp, mode, 0, &raw const program) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn filter() -> Vec<sock_filter> {
    let mut filter = vec![
        step(LOAD, offset_of!(seccomp_data, arch) as u32),
        test(IS, ARCHITECTURE, 1, 0),
        step(ANSWER, libc::SECCOMP_RET_KILL_PROCESS),
        step(LOAD, offset_of!(seccomp_data, nr) as u32),
    ];
    for &call in ALLOWED {
        filter.extend([test(IS, call as u32, 0, 1), step(ANSWER, ALLOW)]);
    }
    filter.extend([
        test(IS, libc::SYS_clone3 as u32, 0, 1),
        step(ANSWER, UNKNOWN),
    ]);
    let runs_as_code = (HAS, libc::PROT_EXEC as u32);
    filter.extend(decide(libc::SYS_mmap, 2, runs_as_code, [REFUSE, ALLOW]));
    filter.extend(decide(libc::SYS_mprotect, 2, runs_as_code, [REFUSE, ALLOW]));
    let is_thread = (HAS, libc::CLONE_THREAD as u32);
    filter.extend(decide(libc::SYS_clone, 0, is_thread, [ALLOW, REFUSE]));
    let names_thread = (IS, libc::PR_SET_NAME as u32);
    filter.extend(decide(libc::SYS_prctl, 0, names_thread, [ALLOW, REFUSE]));
    filter.push(step(ANSWER, REFUSE));
    filter
}

/// Answers one call by the lower half of an argument, with the first answer when the test holds.
fn decide(
    call: c_long,
    argument: usize,
    (kind, value): (u32, u32),
    [yes, no]: [u32; 2],
) -> [sock_filter; 5] {
    let place = offset_of!(seccomp_data, args) + argument * size_of::<u64>();
    [
        test(IS, call as u32, 0, 4),
        step(LOAD, place as u32),
        test(kind, value, 0, 1),
        step(ANSWER, yes),
        step(ANSWER, no),
    ]
}

fn step(code: u32, value: u32) -> sock_filter {
    test(code, value, 0, 0)
}

/// Goes on after as many steps as `yes` or `no` says.
fn test(code: u32, value: u32, yes: u8, no: u8) -> sock_filter {
    sock_filter {
        code: code as u16,
        jt: yes,
        jf: no,
        k: value,
    }
}
