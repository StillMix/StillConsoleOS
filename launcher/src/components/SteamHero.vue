<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { coverFailed, coverLoaded, heroCandidates } from '../covers'
const props = defineProps<{ appid: number }>()
const candidates = computed(() => heroCandidates(props.appid))
const index = ref(0)
const ready = ref(false)
const source = computed(() => candidates.value.urls[index.value])
watch(candidates, () => { index.value = 0; ready.value = false })
function failed() { if (source.value) coverFailed(source.value); ready.value = false; index.value++ }
function loaded(event: Event) {
  const image = event.target as HTMLImageElement
  if (image.naturalWidth < 1280 || image.naturalHeight < 400 || image.naturalWidth / image.naturalHeight < 2) { failed(); return }
  ready.value = true
  if (source.value) coverLoaded(candidates.value.key, source.value)
}
</script>
<template><div class="game-art steam-hero" aria-hidden="true"><img v-if="source" v-show="ready" :key="source" :src="source" alt="" decoding="async" referrerpolicy="no-referrer" @load="loaded" @error="failed" /></div></template>
<style scoped>
.steam-hero{background:radial-gradient(ellipse at 75% 20%,#46665b77,transparent 65%),linear-gradient(135deg,#102c34,#12232b 55%,#111b24)}
.steam-hero img{display:block;width:100%;height:100%;object-fit:cover;object-position:center}
</style>
