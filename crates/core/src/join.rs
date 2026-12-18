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

/// The outputs of `a` and `b` once both are ready. `a` is polled first
/// each time, so that work it starts (requests sent) runs while `b` does
/// its own (card perf-08).
pub fn join2<A: Future, B: Future>(a: A, b: B) -> Join2<A, B> {
    Join2 {
        a: Some(Box::pin(a)),
        b: Some(Box::pin(b)),
        a_out: None,
        b_out: None,
    }
}

/// The future [`join2`] returns.
pub struct Join2<A: Future, B: Future> {
    a: Option<Pin<Box<A>>>,
    b: Option<Pin<Box<B>>>,
    a_out: Option<A::Output>,
    b_out: Option<B::Output>,
}

// As for `JoinAll`: the futures are boxed, the outputs plain values.
impl<A: Future, B: Future> Unpin for Join2<A, B> {}

impl<A: Future, B: Future> Future for Join2<A, B> {
    type Output = (A::Output, B::Output);

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Some(f) = &mut this.a
            && let Poll::Ready(v) = f.as_mut().poll(cx)
        {
            this.a_out = Some(v);
            this.a = None;
        }
        if let Some(f) = &mut this.b
            && let Poll::Ready(v) = f.as_mut().poll(cx)
        {
            this.b_out = Some(v);
            this.b = None;
        }
        match (this.a_out.take(), this.b_out.take()) {
            (Some(a), Some(b)) => Poll::Ready((a, b)),
            (a, b) => {
                this.a_out = a;
                this.b_out = b;
                Poll::Pending
            }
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

    #[test]
    fn two_futures_are_polled_together_first_one_first() {
        let order = std::cell::RefCell::new(Vec::new());
        let a = async {
            order.borrow_mut().push("a");
            After(2, 7).await
        };
        let b = async {
            order.borrow_mut().push("b");
            "done"
        };
        let mut both = join2(a, b);
        let mut cx = Context::from_waker(Waker::noop());
        let mut polls = 0;
        let out = loop {
            polls += 1;
            if let Poll::Ready(out) = Pin::new(&mut both).poll(&mut cx) {
                break out;
            }
        };
        assert_eq!(out, (7, "done"));
        assert_eq!(polls, 3);
        assert_eq!(*order.borrow(), ["a", "b"]);
    }
}
