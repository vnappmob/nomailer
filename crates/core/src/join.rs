//! Waiting for several futures at once, without a runtime (card perf-07,
//! D109): the body prefetch fetches a few groups of messages concurrently
//! on one backend. The core has no executor and no threads (invariant 3);
//! this only polls the futures it is given in turn.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

/// The outputs of `futures`, in their order, once every one is ready.
pub fn join_all<F: Future>(futures: Vec<F>) -> JoinAll<F> {
    let out = futures.iter().map(|_| None).collect();
    JoinAll {
        futures: futures.into_iter().map(|f| Some(Box::pin(f))).collect(),
        out,
    }
}

/// The future [`join_all`] returns.
pub struct JoinAll<F: Future> {
    futures: Vec<Option<Pin<Box<F>>>>,
    out: Vec<Option<F::Output>>,
}

// Nothing in it is pinned in place: the futures are boxed, and the outputs
// are plain values moved out at the end.
impl<F: Future> Unpin for JoinAll<F> {}

impl<F: Future> Future for JoinAll<F> {
    type Output = Vec<F::Output>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        for (slot, out) in this.futures.iter_mut().zip(this.out.iter_mut()) {
            if let Some(f) = slot
                && let Poll::Ready(v) = f.as_mut().poll(cx)
            {
                *out = Some(v);
                *slot = None;
            }
        }
        if this.futures.iter().all(Option::is_none) {
            Poll::Ready(this.out.drain(..).flatten().collect())
        } else {
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::Waker;

    /// Ready after being polled `n` times.
    struct After(u32, u32);

    impl Future for After {
        type Output = u32;
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u32> {
            if self.0 == 0 {
                Poll::Ready(self.1)
            } else {
                self.0 -= 1;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }

    #[test]
    fn outputs_come_in_the_order_given() {
        let mut all = join_all(vec![After(3, 1), After(0, 2), After(1, 3)]);
        let mut cx = Context::from_waker(Waker::noop());
        let mut polls = 0;
        let out = loop {
            polls += 1;
            if let Poll::Ready(out) = Pin::new(&mut all).poll(&mut cx) {
                break out;
            }
        };
        assert_eq!(out, [1, 2, 3]);
        // Polled together, not one after another.
        assert_eq!(polls, 4);
        let none: Vec<After> = Vec::new();
        let mut empty = join_all(none);
        assert_eq!(Pin::new(&mut empty).poll(&mut cx), Poll::Ready(vec![]));
    }
}
