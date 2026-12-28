<script lang="ts">
  const paths = {
    history: 'M3 4v6h6M3 10a9 9 0 1 1 2 8M12 7v5l4 2',
    contents: 'M3 4h18M3 10h10m5 0h3M7 15h6m5 0h3M3 20h10m5 0h3',
    new: 'M6 3h8l4 4v5M6 3v18h6M14 3v5h4M17 14v7M13.5 17.5h7',
    open: 'M3 19V5h7l2 3h8v3M3 19l3-8h16l-3 8z',
    save: 'M4 3h13l4 4v14H3V3z M8 3v6h8V3M7 21v-8h10v8',
    pdf: 'M13 3H5v18h14V9z M13 3v6h6M12 11v7m-3-3 3 3 3-3',
    undo: 'M9 5 3 11l6 6M4 11h10a6 6 0 0 1 6 6v2',
    paste: 'M8 5H5v16h14V5h-3M8 3h8v4H8zM9 12h6M9 16h4',
    redo: 'M15 5l6 6-6 6M20 11H10a6 6 0 0 0-6 6v2',
    left: 'M3 5h18M3 10h12M3 15h18M3 20h12',
    center: 'M3 5h18M6 10h12M3 15h18M6 20h12',
    right: 'M3 5h18M9 10h12M3 15h18M9 20h12',
    justify: 'M3 5h18M3 10h18M3 15h18M3 20h18',
    bullets: 'M3 5h1M3 12h1M3 19h1M9 5h12M9 12h12M9 19h12',
    numbers: 'M3 5l2-1v6M3 15a2 2 0 1 1 3 1.6L3 20h4M10 7h11M10 17h11',
    indent: 'M3 4h18M3 20h18M11 9h10M11 15h10M3 9l4 3-4 3',
    outdent: 'M3 4h18M3 20h18M11 9h10M11 15h10M7 9l-4 3 4 3',
    image: 'M3 4h18v16H3z M3 17l6-6 5 5 3-3 4 4M15 8.5a1 1 0 1 0 2 0 1 1 0 0 0-2 0',
    table: 'M3 4h18v16H3z M3 9h18M3 14h18M9 9v11M15 9v11',
    page: 'M5 8V3h14v5M5 16v5h14v-5M2 12h3m4 0h6m4 0h3',
    find: 'M17 10a7 7 0 1 0-14 0 7 7 0 1 0 14 0M15 15l6 6',
    close: 'M6 6l12 12M6 18 18 6',
    panel: 'M3 4h18v16H3z M14 4v16M17 8h1M17 12h1',
    write: 'M15 5l4 4M4 20l5-1L21 7l-4-4L5 15zM12 20h9'
  };
  let { name }: { name: keyof typeof paths } = $props();
</script>

<svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none"
  stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
  <path d={paths[name]} />
</svg>
