<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import GameArt from './GameArt.vue'
import type { LibraryGame } from '../library'

const props = defineProps<{ games: LibraryGame[]; selectedId: string | null }>()
const emit = defineEmits<{ select: [id: string]; activate: [game: LibraryGame]; up: [] }>()
const viewport = ref<HTMLElement>()
const width = ref(0)
const height = ref(0)
const scrollTop = ref(0)
const gap = 20
const inset = 12
const columns = computed(() => Math.max(2, Math.round((width.value - inset * 2 + gap) / 160)))
const cardWidth = computed(() => Math.max(100, (width.value - inset * 2 - gap * (columns.value - 1)) / columns.value))
const rowHeight = computed(() => Math.round(cardWidth.value * 1.5) + 70)
const rowCount = computed(() => Math.ceil(props.games.length / columns.value))
const selectedIndex = computed(() => props.games.findIndex(game => game.id === props.selectedId))
const items = computed(() => {
  const first = Math.max(0, Math.floor((scrollTop.value - inset) / rowHeight.value) - 1)
  const last = Math.min(rowCount.value, Math.ceil((scrollTop.value + height.value) / rowHeight.value) + 1)
  const indices = new Set<number>()
  for (let index = first * columns.value; index < Math.min(props.games.length, last * columns.value); index++) indices.add(index)
  // Keep the focused card alive when the wheel scrolls it outside the visible window.
  if (selectedIndex.value >= 0) indices.add(selectedIndex.value)
  return [...indices].sort((a, b) => a - b).map(index => ({ game: props.games[index]!, index }))
})
let observer: ResizeObserver | undefined
let frame = 0
function onScroll() {
  if (!frame) frame = requestAnimationFrame(() => { scrollTop.value = viewport.value?.scrollTop ?? 0; frame = 0 })
}
async function focusIndex(index: number) {
  const game = props.games[index]
  const root = viewport.value
  if (!game || !root) return
  emit('select', game.id)
  const top = inset + Math.floor(index / columns.value) * rowHeight.value
  const bottom = top + rowHeight.value - gap
  if (top < root.scrollTop) root.scrollTop = Math.max(0, top - inset)
  else if (bottom > root.scrollTop + root.clientHeight) root.scrollTop = bottom - root.clientHeight + inset
  scrollTop.value = root.scrollTop
  await nextTick()
  root.querySelector<HTMLElement>(`[data-game-index="${index}"]`)?.focus({ preventScroll: true })
}
function navigate(event: Event) {
  const { dx, dy } = (event as CustomEvent<{ dx: number; dy: number }>).detail
  event.preventDefault()
  const index = Number((document.activeElement as HTMLElement)?.dataset.gameIndex)
  if (!Number.isInteger(index)) return
  if (dy < 0 && index < columns.value) { emit('up'); return }
  const target = dx ? index + dx : index + dy * columns.value
  if (dx && Math.floor(target / columns.value) !== Math.floor(index / columns.value)) return
  if (target >= 0 && target < props.games.length) void focusIndex(target)
  else if (dy > 0 && index < (rowCount.value - 1) * columns.value) void focusIndex(props.games.length - 1)
}
watch(() => props.games, () => {
  if (viewport.value) scrollTop.value = viewport.value.scrollTop
})
onMounted(() => {
  observer = new ResizeObserver(([entry]) => {
    if (!entry) return
    width.value = entry.contentRect.width
    height.value = entry.contentRect.height
  })
  if (viewport.value) observer.observe(viewport.value)
})
onUnmounted(() => { observer?.disconnect(); cancelAnimationFrame(frame) })
defineExpose({ focusSelected: () => focusIndex(Math.max(0, selectedIndex.value)) })
</script>

<template>
  <div ref="viewport" class="collection-grid" data-virtual-grid data-nav-row role="grid" aria-label="Моя библиотека Steam" :aria-rowcount="rowCount" :aria-colcount="columns" @scroll.passive="onScroll" @grid-navigate="navigate">
    <div class="collection-space" :style="{ height: `${rowCount * rowHeight + inset * 2}px` }">
      <button v-for="{ game, index } in items" :key="game.id" data-nav :data-game-index="index" :data-initial="game.id === selectedId ? '' : undefined" :class="['library-tile', 'collection-card', { 'is-selected': game.id === selectedId }]" :style="{ width: `${cardWidth}px`, height: `${rowHeight - gap}px`, left: `${inset + (index % columns) * (cardWidth + gap)}px`, top: `${inset + Math.floor(index / columns) * rowHeight}px` }" role="gridcell" :aria-rowindex="Math.floor(index / columns) + 1" :aria-colindex="index % columns + 1" :aria-label="game.title" :aria-selected="game.id === selectedId" @focus="emit('select', game.id)" @click="emit('select', game.id); emit('activate', game)">
        <span class="collection-cover"><GameArt :scene="game.scene" :image-url="game.coverUrl" :appid="game.appid" placeholder lazy /></span>
        <span class="collection-caption">{{ game.title }}</span>
        <span v-if="game.download" class="tile-download"><span>{{ game.download.percent === null ? game.download.status : `${Math.floor(game.download.percent)}%` }}</span><span class="tile-download-track" role="progressbar" aria-label="Скачивание Steam" :aria-valuenow="game.download.percent ?? undefined" aria-valuemin="0" aria-valuemax="100"><i v-if="game.download.percent !== null" :style="{ width: `${game.download.percent}%` }" /></span></span>
      </button>
    </div>
  </div>
</template>
