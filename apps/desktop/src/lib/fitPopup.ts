/** Keep the menu near its trigger even when the last tab wraps or the UI is RTL. */
export function fitPopup(node: HTMLElement) {
  function place() {
    node.style.translate = '';
    const box = node.getBoundingClientRect();
    const gutter = 8;
    const dx = Math.max(gutter - box.left, Math.min(0, window.innerWidth - gutter - box.right));
    node.style.translate = `${dx}px 0`;
    node.style.maxHeight = `${Math.max(0, window.innerHeight - box.top - gutter)}px`;
  }
  // Measure immediately. Defer subsequent writes so resizing the menu does
  // not recursively resize its own observation target in WebKit.
  place();
  let frame = 0;
  const observer = new ResizeObserver(() => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(place);
  });
  observer.observe(node);
  window.addEventListener('resize', place);
  return {
    destroy() {
      observer.disconnect();
      cancelAnimationFrame(frame);
      window.removeEventListener('resize', place);
    }
  };
}
