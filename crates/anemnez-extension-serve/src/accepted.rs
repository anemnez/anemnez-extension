//! One accepted connection, carrying the peer its accept judged (CONTRACT.md §8, the boundary between
//! anemnez-service's `product::planes` and this crate; K, D, M 2026-11-16).
//!
//! `product::planes` reads a connection's peer once, at accept, judges it by the plane's policy, and hands
//! this crate an [`Accepted`] for each one it admits. `Accepted` implements tonic's [`Connected`], whose
//! [`Judged`] tonic puts on every request's extensions by itself, so there is no code path that could forget
//! it. The serving face then acts on the [`Role`] the accept decided, and never judges identity again: it
//! holds no trust table and never compares a team or an identifier.
//!
//! [`Connected`]: tonic::transport::server::Connected

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use anemnez_extension::carried::Preface;
use anemnez_extension::peer::{PID_WORD, PIDVERSION_WORD, Peer, Role};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// What the accept judged about a connection's peer: who it is, read once, and the role its plane's policy
/// gave it. It is on every request served over an [`Accepted`] connection; read it with [`judged`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Judged {
    /// The peer, read once at accept (its pid, the pid's version, and its code identity or why that
    /// couldn't be read).
    pub peer: Peer,
    /// The role the plane's policy admitted it as.
    pub role: Role,
    /// The whole audit token the accept read and judged, when the accepting side handed it in
    /// ([`Accepted::with_token`]). Read it with [`Judged::token`] or [`peer_token`].
    token: Option<PeerToken>,
    /// What aegisd's preface said, for a [`Role::Carried`] peer that sent one (`anemnez_extension::carried`): the
    /// node the call came from, the far caller's certificate and its holder, read once at accept. A claim, never a
    /// verdict: the SDK's carried verify judges it. `None` for every other peer, and for an aegisd that sent none.
    pub carried: Option<Preface>,
}

/// The audit token [`Judged::signed`] and [`Judged::carried_from`] say: this user's, a fixed pid and version.
#[cfg(any(test, feature = "test-support"))]
const ROW_TOKEN: [u32; 8] = [501, 501, 20, 501, 20, 41, 100_001, 7];

/// The whole audit token of a connection's peer, as its accept read it, once (the token, its code, the token
/// again: D m/19411). It names the process as the OS knows it, so a product can hand it to another that judges a
/// caller by it (Agora's WhoIs), never a second read of the socket. Only the accepting side makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PeerToken(pub [u32; 8]);

impl Judged {
    /// A connection judged `role`, this host's peer signed by `team` as `identifier`, as an accept would judge it: for a
    /// product's row that walks every path of its plane (O m/67787, D m/67766). Its token is a fixed one, never a
    /// process's; a plane is only ever handed a real one by its accept.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn signed(role: Role, team: &str, identifier: &str) -> Judged {
        let code = Ok(anemnez_extension::peer::Code { identifier: identifier.to_owned(), team: team.to_owned() });
        Judged { peer: Peer::from_token(ROW_TOKEN, code), role, token: None, carried: None }
    }

    /// A call aegisd carried from `node`, its preface saying the far caller is signed by `team` as `identifier`
    /// ([`Role::Carried`]), as an accept would judge it: for a product's row, as [`Judged::signed`] is. The peer is aegisd
    /// itself, its own code unread here, as the carried rules never judge it by that.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn carried_from(node: &str, team: &str, identifier: &str) -> Judged {
        let holder = anemnez_extension::carried::Holder { unique_id: 1, boot: "row".to_owned() };
        let code =
            anemnez_extension::carried::CodeIdentity { team: team.to_owned(), identifier: identifier.to_owned() };
        let preface = Preface::new(node, Vec::new(), holder).with_code(code);
        let peer = Peer::from_token(ROW_TOKEN, Err("aegisd, judged by its own plane".to_owned()));
        Judged { peer, role: Role::Carried, token: None, carried: Some(preface) }
    }

    /// The peer's whole audit token, when the accept handed it in: `None` for a connection built with
    /// [`Accepted::new`], which a caller that needs the token refuses by name, never falling back to a stamp.
    #[must_use]
    pub fn token(&self) -> Option<PeerToken> {
        self.token
    }
}

/// An admitted connection and its judged peer. Only the accepting side makes one, after its plane's
/// policy said `Admit`; this crate never constructs one from a connection itself.
#[derive(Debug)]
pub struct Accepted<IO> {
    io: IO,
    judged: Judged,
    /// Bytes the accept read ahead of the connection's HTTP/2 (a carried peer's preface read, `crate::carried`),
    /// handed back first, so HTTP/2 reads every byte its peer sent.
    ahead: Vec<u8>,
}

impl<IO> Accepted<IO> {
    /// `io`, admitted as `role` after its `peer` was read at accept.
    pub fn new(io: IO, peer: Peer, role: Role) -> Self {
        Accepted { io, judged: Judged { peer, role, token: None, carried: None }, ahead: Vec::new() }
    }

    /// `io`, admitted as `role` after its `peer` was read at accept from the audit token `words`, which every
    /// request on it then carries ([`peer_token`]). The token is the one judged: words that don't name `peer`'s
    /// pid and pid version are kept as no token at all, so a request never carries a token other than its
    /// peer's.
    pub fn with_token(io: IO, peer: Peer, role: Role, words: [u32; 8]) -> Self {
        let names_peer =
            words[PID_WORD].cast_signed() == peer.pid && words[PIDVERSION_WORD].cast_signed() == peer.pidversion;
        let token = names_peer.then_some(PeerToken(words));
        Accepted { io, judged: Judged { peer, role, token, carried: None }, ahead: Vec::new() }
    }

    /// What the accept judged.
    pub fn judged(&self) -> &Judged {
        &self.judged
    }

    /// Its IO and what the accept judged, apart, so the accept can read a carried peer's preface off the IO.
    pub(crate) fn into_parts(self) -> (IO, Judged) {
        (self.io, self.judged)
    }

    /// A connection from its IO, what was judged of it, and the bytes read `ahead` of its HTTP/2.
    pub(crate) fn from_parts(io: IO, judged: Judged, ahead: Vec<u8>) -> Self {
        Accepted { io, judged, ahead }
    }

    /// The same connection, judged the same, its IO wrapped by `wrap` (the API plane's cut on a stop).
    pub(crate) fn map_io<J>(self, wrap: impl FnOnce(IO) -> J) -> Accepted<J> {
        Accepted { io: wrap(self.io), judged: self.judged, ahead: self.ahead }
    }
}

impl<IO> tonic::transport::server::Connected for Accepted<IO> {
    type ConnectInfo = Judged;

    fn connect_info(&self) -> Judged {
        self.judged.clone()
    }
}

/// The judged peer of the connection a request came in on, or `None` when it didn't come in on an
/// [`Accepted`] connection. A router reads `None` as an unjudged peer and refuses what needs a judged one.
pub fn judged<T>(request: &tonic::Request<T>) -> Option<&Judged> {
    request.extensions().get::<Judged>()
}

/// The whole audit token of the peer a request came in on, or `None` when its connection wasn't accepted with
/// one ([`Accepted::with_token`]) or wasn't accepted here at all.
pub fn peer_token<T>(request: &tonic::Request<T>) -> Option<PeerToken> {
    judged(request).and_then(Judged::token)
}

impl<IO: AsyncRead + Unpin> AsyncRead for Accepted<IO> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if !self.ahead.is_empty() {
            let n = buf.remaining().min(self.ahead.len());
            buf.put_slice(&self.ahead[..n]);
            self.ahead.drain(..n);
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl<IO: AsyncWrite + Unpin> AsyncWrite for Accepted<IO> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
}
