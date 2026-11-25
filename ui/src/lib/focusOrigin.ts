// Focus goes back where it came from (ux-03). When a menu or dialog that took
// the focus closes, WebKit leaves the focus on the page body, and the next Tab
// starts again from the top of the window. Called while the component is set
// up (before it moves the focus), the returned function is its destroy step.

/** Remembers the focused element; the returned function focuses it again if the focus was lost. */
export function focusOrigin(doc: Document = document): () => void {
  const origin = doc.activeElement;
  return () => {
    // After the component's elements are gone, so a focus inside them is lost by then.
    setTimeout(() => {
      const now = doc.activeElement;
      const lost = now === null || now === doc.body || !now.isConnected;
      if (lost && origin instanceof HTMLElement && origin !== doc.body && origin.isConnected) origin.focus();
    }, 0);
  };
}
