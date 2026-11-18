<script>
  // 16 px stroke icons in the style of VS Code's Codicons.
  let { name, size = 16 } = $props();
  const paths = {
    watch: '<rect x="4" y="1" width="8" height="3" rx="1"/><rect x="4" y="12" width="8" height="3" rx="1"/><circle cx="8" cy="8" r="4.5"/><path d="M8 5.8V8l1.6 1"/>',
    overview: '<rect x="2" y="2" width="5" height="5" rx="1"/><rect x="9" y="2" width="5" height="5" rx="1"/><rect x="2" y="9" width="5" height="5" rx="1"/><rect x="9" y="9" width="5" height="5" rx="1"/>',
    update: '<path d="M13 8a5 5 0 1 1-1.5-3.6"/><path d="M12 1.5v3h-3"/>',
    apps: '<rect x="2" y="2" width="5" height="5" rx="1"/><rect x="9" y="2" width="5" height="5" rx="1"/><rect x="2" y="9" width="5" height="5" rx="1"/><path d="M11.5 9v5M9 11.5h5"/>',
    music: '<path d="M6 12V3l7-1.5V10.5"/><circle cx="4.5" cy="12" r="1.8"/><circle cx="11.5" cy="10.5" r="1.8"/>',
    map: '<path d="M1.5 3.5l4-1.5 5 2 4-1.5v10l-4 1.5-5-2-4 1.5z M5.5 2v10 M10.5 4v10"/>',
    activity: '<path d="M1 8.5h3l2-5 3 9 2-4h4"/>',
    backup: '<rect x="2" y="2.5" width="12" height="3" rx="0.5"/><path d="M3 5.5v8h10v-8 M6 8.5h4"/>',
    gear: '<circle cx="8" cy="8" r="2.2"/><path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4"/>',
    folder: '<path d="M1.5 3.5h4.5l1.5 1.5h7v8h-13z"/>',
    search: '<circle cx="7" cy="7" r="4.5"/><path d="M10.3 10.3l4 4"/>',
    min: '<path d="M3 8h10"/>',
    max: '<rect x="3.5" y="3.5" width="9" height="9"/>',
    restore: '<rect x="3.5" y="5.5" width="7" height="7"/><path d="M5.5 5.5v-2h7v7h-2"/>',
    close: '<path d="M3.5 3.5l9 9M12.5 3.5l-9 9"/>',
    x: '<path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/>',
    output: '<path d="M2 3.5h12M2 7h8M2 10.5h10M2 14h6"/>',
    sync: '<path d="M2.5 6.5a5.5 5.5 0 0 1 10-2.5M13.5 9.5a5.5 5.5 0 0 1-10 2.5"/><path d="M12.8 1.5v2.8H10M3.2 14.5v-2.8H6"/>',
  };
</script>

<svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1" aria-hidden="true">
  {@html paths[name] ?? ""}
</svg>
