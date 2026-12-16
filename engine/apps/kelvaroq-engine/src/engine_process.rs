// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

const PROCESS_CREATION_MITIGATION_POLICY_BOTTOM_UP_ASLR_ALWAYS_ON: u64 = 1 << 16;
const PROCESS_CREATION_MITIGATION_POLICY_HIGH_ENTROPY_ASLR_ALWAYS_ON: u64 = 1 << 20;
const POLICY: u64 = PROCESS_CREATION_MITIGATION_POLICY_BOTTOM_UP_ASLR_ALWAYS_ON
    | PROCESS_CREATION_MITIGATION_POLICY_HIGH_ENTROPY_ASLR_ALWAYS_ON;

pub(crate) fn enabled() -> bool {
    std::env::var_os("KELVAROQ_FORCE_BOTTOMUP_ASLR").is_none_or(|v| v != "0")
}

fn checked(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut units: Vec<_> = text.encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "embedded NUL"));
    }
    units.push(0);
    Ok(units)
}

fn command_line(command: &Command) -> io::Result<Vec<u16>> {
    let mut line = Vec::new();
    let quote = u16::from(b'"');
    let slash = u16::from(b'\\');
    for arg in std::iter::once(command.get_program()).chain(command.get_args()) {
        if !line.is_empty() {
            line.push(u16::from(b' '));
        }
        line.push(quote);
        let mut pending = 0;
        for c in arg.encode_wide() {
            if c == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "NUL in argument",
                ));
            }
            if c == slash {
                pending += 1;
                continue;
            }
            let count = if c == quote { 2 * pending + 1 } else { pending };
            line.extend(std::iter::repeat_n(slash, count));
            line.push(c);
            pending = 0;
        }
        line.extend(std::iter::repeat_n(slash, 2 * pending));
        line.push(quote);
    }
    line.push(0);
    Ok(line)
}

fn environment(command: &Command) -> io::Result<Vec<u16>> {
    let mut vars: Vec<_> = std::env::vars_os().collect();
    for (name, value) in command.get_envs() {
        vars.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        if let Some(value) = value {
            vars.push((name.to_owned(), value.to_owned()));
        }
    }
    vars.sort_by_cached_key(|(name, _)| {
        name.to_string_lossy()
            .to_uppercase()
            .encode_utf16()
            .collect::<Vec<_>>()
    });
    let mut block = Vec::new();
    for (mut key, value) in vars {
        key.push("=");
        key.push(value);
        block.extend(wide(&key)?);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

fn duplicate(source: &dyn AsRawHandle, inherit: bool, input: bool) -> io::Result<OwnedHandle> {
    let mut handle = source.as_raw_handle();
    let device;
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        device = std::fs::OpenOptions::new()
            .read(input)
            .write(!input)
            .open("NUL")?;
        handle = device.as_raw_handle();
    }
    let mut copy = null_mut();
    unsafe {
        let me = GetCurrentProcess();
        checked(DuplicateHandle(
            me,
            handle,
            me,
            &mut copy,
            0,
            inherit.into(),
            DUPLICATE_SAME_ACCESS,
        ))?;
        Ok(OwnedHandle::from_raw_handle(copy))
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut bytes = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
            if bytes == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut list = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            checked(InitializeProcThreadAttributeList(
                list.as_mut_ptr().cast(),
                2,
                0,
                &mut bytes,
            ))?;
            Ok(Self(list))
        }
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.ptr()) };
    }
}

pub(crate) enum Child {
    Default(std::process::Child),
    Protected(OwnedHandle, u32),
}

pub(crate) fn spawn(
    command: &mut Command,
    [stdin, stdout, stderr]: [&dyn AsRawHandle; 3],
    flags: u32,
) -> io::Result<Child> {
    let force = enabled();
    let env = force.then(|| environment(command)).transpose()?;
    let input = duplicate(stdin, force, true)?;
    let output = duplicate(stdout, force, false)?;
    let error = duplicate(stderr, force, false)?;
    let Some(env) = env else {
        return command
            .creation_flags(flags)
            .stdin(input)
            .stdout(output)
            .stderr(error)
            .spawn()
            .map(Child::Default);
    };
    let exe = wide(command.get_program())?;
    let mut line = command_line(command)?;
    let dir = command
        .get_current_dir()
        .map(|p| wide(p.as_os_str()))
        .transpose()?;
    let handles: [HANDLE; 3] = [
        input.as_raw_handle(),
        output.as_raw_handle(),
        error.as_raw_handle(),
    ];
    let policy = POLICY;
    let mut list = Attributes::new()?;
    let mut process = PROCESS_INFORMATION::default();
    unsafe {
        for (attribute, data, size) in [
            (
                PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
                (&raw const policy).cast(),
                size_of_val(&policy),
            ),
            (
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                handles.as_ptr().cast(),
                size_of_val(&handles),
            ),
        ] {
            checked(UpdateProcThreadAttribute(
                list.ptr(),
                0,
                attribute as usize,
                data,
                size,
                null_mut(),
                null(),
            ))?;
        }
        let info = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: handles[0],
                hStdOutput: handles[1],
                hStdError: handles[2],
                ..Default::default()
            },
            lpAttributeList: list.ptr(),
        };
        checked(CreateProcessW(
            exe.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            flags | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            env.as_ptr().cast(),
            dir.as_ref().map_or(null(), |v| v.as_ptr()),
            &info.StartupInfo,
            &mut process,
        ))?;
        drop(OwnedHandle::from_raw_handle(process.hThread));
        Ok(Child::Protected(
            OwnedHandle::from_raw_handle(process.hProcess),
            process.dwProcessId,
        ))
    }
}

impl Child {
    pub(crate) fn id(&self) -> u32 {
        match self {
            Self::Default(child) => child.id(),
            Self::Protected(_, id) => *id,
        }
    }

    pub(crate) fn kill(&mut self) -> io::Result<()> {
        match self {
            Self::Default(child) => child.kill(),
            Self::Protected(handle, _) => unsafe {
                checked(windows_sys::Win32::System::Threading::TerminateProcess(
                    handle.as_raw_handle(),
                    1,
                ))
            },
        }
    }

    fn poll(&mut self, timeout: u32) -> io::Result<Option<ExitStatus>> {
        let handle = match self {
            Self::Default(child) if timeout == 0 => return child.try_wait(),
            Self::Default(child) => return child.wait().map(Some),
            Self::Protected(handle, _) => handle.as_raw_handle(),
        };
        unsafe {
            match WaitForSingleObject(handle, timeout) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    checked(GetExitCodeProcess(handle, &mut code))?;
                    Ok(Some(ExitStatus::from_raw(code)))
                }
                _ => Err(io::Error::last_os_error()),
            }
        }
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.poll(0)
    }

    pub(crate) fn wait(&mut self) -> io::Result<ExitStatus> {
        self.poll(INFINITE)?
            .ok_or_else(|| io::Error::other("process wait timed out"))
    }
}
