//! Processes (one thread each), preemptive round-robin scheduling, system calls.
use crate::mm::{self, Space, NX, PAGE, USER_BASE, W};
use crate::object::*;
use crate::sync::Global;
use crate::{cpu, io};
use abi::*;
use alloc::{rc::Rc, vec::Vec};

pub const MAX: usize = 12;
const KSTACK: usize = 16384;
pub const USTACK_TOP: u64 = 0x7000_0000;
const USTACK_PAGES: u64 = 4;
const SLICE: u32 = 2; // timer ticks

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub r15: u64, pub r14: u64, pub r13: u64, pub r12: u64, pub r11: u64, pub r10: u64,
    pub r9: u64, pub r8: u64, pub rbp: u64, pub rdi: u64, pub rsi: u64, pub rdx: u64,
    pub rcx: u64, pub rbx: u64, pub rax: u64,
    pub vector: u64, pub error: u64,
    pub rip: u64, pub cs: u64, pub rflags: u64, pub rsp: u64, pub ss: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State { Ready, Blocked, Dead }

pub struct Task {
    pub name: &'static str,
    pub state: State,
    pub space: Option<Space>,
    frame: *mut Frame,
    pub handles: Table,
    pub preempted: u32,
    /// Exit code, or None if killed by a fault.
    pub exit: Option<u64>,
}

#[repr(align(16))]
#[derive(Clone, Copy)]
struct Stack([u8; KSTACK]);
static STACKS: Global<[Stack; MAX]> = Global::new([Stack([0; KSTACK]); MAX]);

pub struct Sched {
    pub tasks: Vec<Task>,
    current: usize,
    slice: u32,
}
pub static SCHED: Global<Sched> = Global::new(Sched { tasks: Vec::new(), current: 0, slice: 0 });

extern "C" {
    fn enter_first(frame: *mut Frame) -> !;
}

/// Image layout: header [text_end, ro_end, mem_end, entry] then code, constants, data.
pub fn spawn(name: &'static str, image: &[u8], role: u64, handles: Vec<Handle>) {
    let s = unsafe { SCHED.get() };
    let id = s.tasks.len();
    assert!(id < MAX);
    let word = |i: usize| u64::from_le_bytes(image[i * 8..i * 8 + 8].try_into().unwrap());
    let (text_end, ro_end, mem_end) = (word(0), word(1), word(2));
    let mut space = Space::new().expect("out of memory");
    let mut va = USER_BASE;
    while va < mem_end {
        let flags = if va < text_end { 0 } else if va < ro_end { NX } else { W | NX };
        let pa = space.map(va, flags).expect("out of memory");
        let off = (va - USER_BASE) as usize;
        if off < image.len() {
            let n = (image.len() - off).min(PAGE as usize);
            unsafe { core::ptr::copy_nonoverlapping(image[off..].as_ptr(), pa as *mut u8, n) };
        }
        va += PAGE;
    }
    for i in 1..=USTACK_PAGES {
        space.map(USTACK_TOP - i * PAGE, W | NX).expect("out of memory");
    }
    let mut table = Table::default();
    let mut values = [0u64; 2];
    for (i, h) in handles.into_iter().enumerate() {
        values[i] = table.insert(h).unwrap();
    }
    let frame = unsafe {
        let top = STACKS.get()[id].0.as_mut_ptr().add(KSTACK);
        let f = (top as *mut Frame).sub(1);
        f.write(Frame {
            rdi: role,
            rsi: values[0],
            rdx: values[1],
            rip: word(3),
            cs: cpu::UCODE,
            ss: cpu::UDATA,
            rflags: 0x202,
            rsp: USTACK_TOP - 8,
            ..Default::default()
        });
        f
    };
    s.tasks.push(Task { name, state: State::Ready, space: Some(space), frame, handles: table, preempted: 0, exit: None });
}

impl Sched {
    unsafe fn activate(&mut self, i: usize) -> *mut Frame {
        self.current = i;
        self.slice = 0;
        let t = &self.tasks[i];
        mm::switch(t.space.as_ref().unwrap().pml4);
        cpu::set_kernel_stack(STACKS.get()[i].0.as_ptr() as u64 + KSTACK as u64);
        t.frame
    }

    /// Pick the next ready task. With none left, hand over to the test verdict.
    unsafe fn next(&mut self) -> *mut Frame {
        let n = self.tasks.len();
        for k in 1..=n {
            let i = (self.current + k) % n;
            if self.tasks[i].state == State::Ready {
                return self.activate(i);
            }
        }
        mm::switch(mm::kernel_space());
        crate::finish(self)
    }

    fn wake_all(&mut self) {
        // Blocked receivers retry their system call and block again if still empty.
        for t in &mut self.tasks {
            if t.state == State::Blocked {
                t.state = State::Ready;
            }
        }
    }

    unsafe fn kill(&mut self, i: usize, exit: Option<u64>) {
        mm::switch(mm::kernel_space());
        let t = &mut self.tasks[i];
        t.state = State::Dead;
        t.exit = exit;
        t.handles = Table::default(); // closes channels
        if let Some(s) = t.space.take() {
            s.destroy();
        }
    }
}

pub unsafe fn enter_space(i: usize) {
    mm::switch(SCHED.get().tasks[i].space.as_ref().unwrap().pml4);
}

pub unsafe fn start() -> ! {
    let s = SCHED.get();
    enter_first(s.activate(0))
}

pub unsafe fn on_tick(f: *mut Frame) -> *mut Frame {
    let s = SCHED.get();
    s.slice += 1;
    if s.slice < SLICE {
        return f;
    }
    let c = s.current;
    s.tasks[c].frame = f;
    s.tasks[c].preempted += 1;
    s.next()
}

pub unsafe fn on_user_fault(f: &Frame, addr: u64) -> *mut Frame {
    let s = SCHED.get();
    let c = s.current;
    kprintln!("kernel: killed '{}' (vector {}, address {:#x}, rip {:#x})", s.tasks[c].name, f.vector, addr, f.rip);
    s.kill(c, None);
    s.wake_all();
    s.next()
}

pub unsafe fn on_syscall(f: *mut Frame) -> *mut Frame {
    let s = SCHED.get();
    let c = s.current;
    s.tasks[c].frame = f;
    let r = &mut *f;
    if r.rax == SYS_EXIT {
        s.kill(c, Some(r.rdi));
        s.wake_all();
        return s.next();
    }
    match syscall(&mut s.tasks[c], r) {
        Ok(Some(v)) => {
            let number = r.rax;
            r.rax = v;
            // Only these can change what a blocked receiver sees.
            if number == SYS_SEND || number == SYS_CLOSE {
                s.wake_all();
            }
            f
        }
        Ok(None) => {
            r.rip -= 2; // re-execute `int 0x80` when woken
            s.tasks[c].state = State::Blocked;
            s.next()
        }
        Err(e) => {
            r.rax = e as u64;
            f
        }
    }
}

/// Ok(None) means the caller must block.
fn syscall(t: &mut Task, r: &Frame) -> Result<Option<u64>, i64> {
    let space = t.space.as_ref().unwrap();
    let channel = |h: Handle| match h.object {
        Object::Channel(e) => Ok(e),
        _ => Err(E_INVALID),
    };
    match r.rax {
        SYS_WRITE => {
            let h = t.handles.get(r.rdi, R_WRITE)?;
            if !matches!(h.object, Object::Console) {
                return Err(E_INVALID);
            }
            let mut buf = [0u8; 128];
            let len = r.rdx as usize;
            if len > buf.len() {
                return Err(E_INVALID);
            }
            if !space.copy(r.rsi, buf.as_mut_ptr(), len, false) {
                return Err(E_FAULT);
            }
            io::Serial.bytes(&buf[..len]);
            Ok(Some(len as u64))
        }
        SYS_SEND => {
            let end = channel(t.handles.get(r.rdi, R_WRITE)?)?;
            let len = r.rdx as usize;
            if len > MSG_MAX {
                return Err(E_INVALID);
            }
            let mut data = alloc::vec![0u8; len];
            if !space.copy(r.rsi, data.as_mut_ptr(), len, false) {
                return Err(E_FAULT);
            }
            // Nothing may be taken from the sender unless delivery is certain.
            end.can_send()?;
            let moved = if r.r10 == NO_HANDLE {
                None
            } else {
                let h = t.handles.get(r.r10, R_TRANSFER)?;
                // Sending a channel over itself would create an unreclaimable cycle.
                if matches!(&h.object, Object::Channel(e) if Rc::ptr_eq(&e.chan, &end.chan)) {
                    return Err(E_INVALID);
                }
                Some(t.handles.take(r.r10)?)
            };
            end.send(Message { data, handle: moved });
            Ok(Some(0))
        }
        SYS_RECV => {
            let end = channel(t.handles.get(r.rdi, R_READ)?)?;
            let Some(len) = end.peek_len()? else { return Ok(None) };
            if len > r.rdx as usize {
                return Err(E_INVALID);
            }
            // Validate every output before consuming the message.
            let mut none = NO_HANDLE.to_le_bytes();
            if !space.copy(r.r10, none.as_mut_ptr(), 8, true) {
                return Err(E_FAULT);
            }
            let mut probe = [0u8; MSG_MAX];
            if !space.copy(r.rsi, probe.as_mut_ptr(), len, false)
                || !space.copy(r.rsi, probe.as_mut_ptr(), len, true)
            {
                return Err(E_FAULT);
            }
            if !t.handles.has_room() {
                return Err(E_FULL);
            }
            let mut m = end.pop().unwrap();
            space.copy(r.rsi, m.data.as_mut_ptr(), len, true);
            if let Some(h) = m.handle {
                let mut v = t.handles.insert(h)?.to_le_bytes();
                space.copy(r.r10, v.as_mut_ptr(), 8, true);
            }
            Ok(Some(len as u64))
        }
        SYS_CLOSE => {
            t.handles.take(r.rdi)?;
            Ok(Some(0))
        }
        SYS_DUP => {
            let mut h = t.handles.get(r.rdi, R_DUP)?;
            h.rights &= r.rsi as u32; // rights can only shrink
            t.handles.insert(h).map(Some)
        }
        _ => Err(E_NO_SYSCALL),
    }
}
