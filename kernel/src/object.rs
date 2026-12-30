//! Capabilities: handles to kernel objects with rights.
use abi::*;
use alloc::{collections::VecDeque, rc::Rc, vec::Vec};
use core::cell::RefCell;

const QUEUE: usize = 4;
pub const HANDLES: usize = 16;

pub struct Message {
    pub data: Vec<u8>,
    pub handle: Option<Handle>,
}

#[derive(Default)]
pub struct Side {
    inbox: VecDeque<Message>,
    closed: bool,
}

pub type Channel = RefCell<[Side; 2]>;

/// One end of a channel. Dropping the last reference closes that end.
pub struct End {
    pub chan: Rc<Channel>,
    pub side: usize,
}

impl End {
    pub fn pair() -> (Rc<End>, Rc<End>) {
        let chan: Rc<Channel> = Rc::new(Default::default());
        (Rc::new(End { chan: chan.clone(), side: 0 }), Rc::new(End { chan, side: 1 }))
    }
    /// Whether a send would succeed. Check this before taking anything from the sender.
    pub fn can_send(&self) -> Result<(), i64> {
        let peer = &self.chan.borrow()[self.side ^ 1];
        if peer.closed {
            Err(E_PEER_CLOSED)
        } else if peer.inbox.len() == QUEUE {
            Err(E_FULL)
        } else {
            Ok(())
        }
    }
    pub fn send(&self, m: Message) {
        self.chan.borrow_mut()[self.side ^ 1].inbox.push_back(m);
    }
    /// Ok(None) means "would block".
    pub fn peek_len(&self) -> Result<Option<usize>, i64> {
        let c = self.chan.borrow();
        match c[self.side].inbox.front() {
            Some(m) => Ok(Some(m.data.len())),
            None if c[self.side ^ 1].closed => Err(E_PEER_CLOSED),
            None => Ok(None),
        }
    }
    pub fn pop(&self) -> Option<Message> {
        self.chan.borrow_mut()[self.side].inbox.pop_front()
    }
}

impl Drop for End {
    fn drop(&mut self) {
        // Take queued messages out before dropping them: they may hold other ends.
        let pending = {
            let mut c = self.chan.borrow_mut();
            c[self.side].closed = true;
            core::mem::take(&mut c[self.side].inbox)
        };
        drop(pending);
    }
}

#[derive(Clone)]
pub enum Object {
    Console,
    Channel(Rc<End>),
}

#[derive(Clone)]
pub struct Handle {
    pub object: Object,
    pub rights: u32,
}

/// Handle value = generation << 8 | slot, so a stale value never aliases a new object.
#[derive(Default)]
pub struct Table {
    slots: [(u32, Option<Handle>); HANDLES],
}

impl Table {
    pub fn insert(&mut self, h: Handle) -> Result<u64, i64> {
        let (i, s) = self.slots.iter_mut().enumerate().find(|(_, s)| s.1.is_none()).ok_or(E_FULL)?;
        s.0 = s.0.wrapping_add(1);
        s.1 = Some(h);
        Ok((s.0 as u64) << 8 | i as u64)
    }
    fn slot(&mut self, v: u64) -> Result<&mut Option<Handle>, i64> {
        let s = self.slots.get_mut((v & 0xff) as usize).ok_or(E_BAD_HANDLE)?;
        if (s.0 as u64) != v >> 8 || s.1.is_none() {
            return Err(E_BAD_HANDLE);
        }
        Ok(&mut s.1)
    }
    pub fn get(&mut self, v: u64, need: u32) -> Result<Handle, i64> {
        let h = self.slot(v)?.as_ref().unwrap();
        if h.rights & need != need {
            return Err(E_ACCESS);
        }
        Ok(h.clone())
    }
    pub fn take(&mut self, v: u64) -> Result<Handle, i64> {
        Ok(self.slot(v)?.take().unwrap())
    }
    pub fn has_room(&self) -> bool {
        self.slots.iter().any(|s| s.1.is_none())
    }
}
