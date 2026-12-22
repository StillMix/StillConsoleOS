<script setup lang="ts">
withDefaults(defineProps<{ name: string; size?: number }>(), { size: 24 })
const paths: Record<string, string> = {
  library: 'M4 4h6v7H4z M14 4h6v7h-6z M4 15h6v5H4z M14 15h6v5h-6z',
  store: 'M3 9h18l-2-5H5L3 9Z M4 9v11h16V9 M9 20v-6h6v6 M3 9c0 4 5 4 5 0 0 4 8 4 8 0 0 4 5 4 5 0',
  settings: 'm9 3-.8 2.4-2.5.5-2 3.4 1.6 2-.8 2.5 2 3.5 2.5-.3 1.8 1.8h4.4l1-2.3 2.5-.5 2-3.5-1.6-2 .8-2.5-2-3.5-2.5.3L13.5 3H9Z M15 11a3 3 0 1 1-6 0 3 3 0 0 1 6 0',
  profile: 'M16 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0 M4 21v-2a8 8 0 0 1 16 0v2',
  gamepad: 'M7 7h10c3 0 4 3 4.5 6l.5 4c0 3-3 4-5 1l-2-2H9l-2 2c-2 3-5 2-5-1l.5-4C3 10 4 7 7 7Z M7 10v5 M4.5 12.5h5 M16 11h.01 M19 14h.01',
  play: 'm9 5 11 7-11 7V5Z',
  arrow: 'M5 12h14 m-6-6 6 6-6 6',
  check: 'm5 12 4 4L19 6',
  heart: 'M20 5c-3-3-6-1-8 1-2-2-5-4-8-1-4 4 0 9 8 15 8-6 12-11 8-15Z',
  download: 'M12 3v12 m-5-5 5 5 5-5 M4 16v5h16v-5',
  trophy: 'M7 3h10v7a5 5 0 0 1-10 0V3Z M7 5H3v3a5 5 0 0 0 5 5 M17 5h4v3a5 5 0 0 1-5 5 M12 15v6 M8 21h8',
  volume: 'M11 4 5 9H2v6h3l6 5V4Z M15 8a6 6 0 0 1 0 8 M18 4a11 11 0 0 1 0 16',
  bell: 'M5 16V9a7 7 0 0 1 14 0v7l2 3H3l2-3Z M9 22h6',
  display: 'M3 3h18v14H3z M12 17v4 M7 21h10',
  wifi: 'M2 8a16 16 0 0 1 20 0 M5 12a11 11 0 0 1 14 0 M8 16a6 6 0 0 1 8 0 M12 20h.01',
  clock: 'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0 M12 6v6l4 2',
  close: 'm6 6 12 12 M6 18 18 6',
}
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path :d="paths[name] || paths.gamepad" /></svg>
</template>
