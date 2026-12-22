<script setup lang="ts">
import { computed, ref, useId, watch } from 'vue'
import { coverCandidates, coverFailed, coverLoaded } from '../covers'
const props = defineProps<{ scene: string; imageUrl?: string; appid?: number; placeholder?: boolean; lazy?: boolean }>()
const candidates = computed(() => coverCandidates(props.appid, props.imageUrl))
const index = ref(0)
const source = computed(() => candidates.value.urls[index.value])
watch(candidates, () => { index.value = 0 })
function failed() { if (source.value) coverFailed(source.value); index.value++ }
function loaded() { if (source.value) coverLoaded(candidates.value.key, source.value) }
const id = useId().replace(/:/g, '')
</script>

<template>
  <img v-if="source" class="game-art" :src="source" alt="" :loading="lazy ? 'lazy' : 'eager'" :fetchpriority="lazy ? 'low' : 'auto'" decoding="async" referrerpolicy="no-referrer" @error="failed" @load="loaded" />
  <div v-else-if="placeholder || appid" class="game-art cover-fallback" aria-hidden="true"><img src="/favicon.svg" alt="" width="64" height="64" /></div>
  <svg v-else class="game-art" viewBox="0 0 1000 650" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
    <defs>
      <linearGradient :id="`${id}-space`" x2=".8" y2="1"><stop stop-color="#112b36"/><stop offset=".6" stop-color="#4c7b7b"/><stop offset="1" stop-color="#192a2f"/></linearGradient>
      <linearGradient :id="`${id}-sand`" x2=".4" y2="1"><stop stop-color="#e4c5a1"/><stop offset="1" stop-color="#8d453d"/></linearGradient>
      <linearGradient :id="`${id}-neon`" x2="1" y2="1"><stop stop-color="#25234b"/><stop offset=".55" stop-color="#833a72"/><stop offset="1" stop-color="#183b66"/></linearGradient>
      <linearGradient :id="`${id}-green`" x2=".7" y2="1"><stop stop-color="#244c44"/><stop offset="1" stop-color="#a2b17e"/></linearGradient>
      <radialGradient :id="`${id}-moon`" cx=".3" cy=".25"><stop stop-color="#f3e7d4"/><stop offset=".7" stop-color="#b9c9b9"/><stop offset="1" stop-color="#608782"/></radialGradient>
      <filter :id="`${id}-glow`"><feGaussianBlur stdDeviation="20"/></filter>
      <pattern :id="`${id}-stars`" width="161" height="137" patternUnits="userSpaceOnUse"><circle cx="21" cy="31" r="1" fill="white" opacity=".55"/><circle cx="113" cy="95" r="1.5" fill="white" opacity=".35"/></pattern>
    </defs>
    <template v-if="scene === 'orbit'">
      <rect width="1000" height="650" :fill="`url(#${id}-space)`"/>
      <rect width="1000" height="650" :fill="`url(#${id}-stars)`"/>
      <ellipse cx="690" cy="280" rx="235" ry="220" fill="#c3d6c3" opacity=".12" :filter="`url(#${id}-glow)`"/>
      <circle cx="700" cy="253" r="173" :fill="`url(#${id}-moon)`"/>
      <g fill="#637f7c" opacity=".18"><circle cx="637" cy="193" r="34"/><circle cx="767" cy="294" r="57"/><circle cx="696" cy="326" r="19"/><circle cx="747" cy="154" r="21"/><circle cx="622" cy="277" r="14"/></g>
      <path d="m0 475 110-71 85 48 110-79 120 86 99-26 140 56 111-45 225 62v144H0Z" fill="#365455"/>
      <path d="m0 544 158-66 132 64 155-69 145 60 167-67 243 116v68H0Z" fill="#1c3439"/>
      <path d="M0 620 280 550l193 36 201-64 326 93v35H0Z" fill="#10242b"/>
      <g transform="translate(720 432)"><ellipse cx="1" cy="134" rx="42" ry="8" fill="#071b22"/><path d="m-15 69-8 58h13L1 83l8 44h14L18 68" fill="#b2c2b9"/><rect x="-22" y="17" width="42" height="60" rx="15" fill="#d5d9c6"/><rect x="-32" y="27" width="14" height="39" rx="5" fill="#80928e"/><path d="m-22 33-16 39 10 4 18-31 M20 32l14 33-10 5-17-28" fill="#bdc8b7"/><circle cy="8" r="21" fill="#d6dcca"/><path d="M-15 3q15-15 30 0v10q-15 10-30 0Z" fill="#243f46"/><path d="M-11 1h16" stroke="#93b5ac" stroke-width="3"/></g>
    </template>
    <template v-else-if="scene === 'dune'">
      <rect width="1000" height="650" :fill="`url(#${id}-sand)`"/><circle cx="700" cy="182" r="90" fill="#ffe3b6"/>
      <path d="M0 330Q250 200 550 390T1100 300V650H0" fill="#b7775a"/><path d="M0 500Q400 200 760 470T1100 420V650H0" fill="#854b40"/><path d="M0 560Q500 390 1000 580V650H0" fill="#4b3434"/>
      <path d="m550 450 28-110 27 110-27-15Z" fill="#252f31"/><path d="m578 340 9 109 52 24-40-83Z" fill="#d6ac83"/><path d="M572 448v41m14-41v41" stroke="#252f31" stroke-width="8"/>
    </template>
    <template v-else-if="scene === 'neon'">
      <rect width="1000" height="650" :fill="`url(#${id}-neon)`"/><circle cx="500" cy="270" r="130" fill="#f58eaa" opacity=".75"/>
      <g fill="#171f39"><path d="M0 130h100v330H0z M130 240h90v220h-90z M245 80h110v380H245z M680 140h125v320H680z M835 50h110v410H835z M960 220h40v240h-40z"/></g>
      <path d="m380 430-220 220h680L620 430Z" fill="#25253e"/><path d="M500 450v35m0 30v60m0 30v45 M355 460 180 650 M645 460l175 190" stroke="#ef8dce" stroke-width="5"/>
      <g fill="#49d9dd"><path d="M267 110h12v220h-12z M703 190h10v180h-10z M850 90h10v280h-10z"/></g>
      <path d="m360 520 45-55h190l45 55 15 70H345Z" fill="#111c34" stroke="#9073ae" stroke-width="5"/><path d="m414 474-25 43h222l-25-43Z" fill="#6c82a8"/><path d="M365 544h72m126 0h72" stroke="#fcb5d6" stroke-width="12"/>
    </template>
    <template v-else-if="scene === 'forest'">
      <rect width="1000" height="650" :fill="`url(#${id}-green)`"/><circle cx="590" cy="210" r="100" fill="#d8d9aa" opacity=".6"/>
      <path d="M0 530 240 210l150 230 130-260 220 310 120-200 140 250v120H0" fill="#446c57"/>
      <g fill="#1a443d"><path d="m130 50-170 480h340Z M850 0 650 560h400Z M370 110 220 570h300Z"/><path d="M105 390h45v260h-45z M825 400h55v250h-55z"/></g>
      <path d="M350 650q230-200 270-230-70 140-100 230" fill="#b5c69c"/><g fill="#e6e9b5"><circle cx="540" cy="418" r="7"/><circle cx="610" cy="366" r="5"/><circle cx="480" cy="350" r="4"/></g>
    </template>
    <template v-else-if="scene === 'peak'">
      <rect width="1000" height="650" fill="#8ba9bd"/><circle cx="740" cy="160" r="85" fill="#eddbb6"/><path d="m0 600 340-480 260 290 150-150 250 340" fill="#c7d2d3"/><path d="m340 120-84 250 93-42 61 54 40-68Z" fill="#eef1e8"/><path d="m0 650 230-260 130 170 220-300 420 390" fill="#597b90"/><path d="m580 260-79 159 84-37 84 37Z" fill="#d5dedc"/><path d="m0 650 220-111 210 64 190-87 380 134" fill="#263e54"/>
    </template>
    <template v-else>
      <rect width="1000" height="650" fill="#cc9b73"/><circle cx="500" cy="260" r="180" fill="#e9c98e"/><path d="m0 420 240-180 300 210 200-150 260 130v220H0" fill="#997257"/><path d="M0 560q300-160 500 0t500 0v90H0" fill="#3e6258"/><g transform="translate(490 300)" fill="#253f3c"><rect x="-60" y="35" width="120" height="150"/><path d="m-100 40 100-85 100 85Z"/><rect x="-20" y="100" width="40" height="85" fill="#dcaa72"/><path d="M-150 180H150v15h-300Z"/></g>
    </template>
    <rect width="1000" height="650" fill="none" stroke="#fff" stroke-opacity=".04" stroke-width="3"/>
  </svg>
</template>
