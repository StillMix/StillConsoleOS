<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import GameArt from './GameArt.vue'
import Icon from './Icon.vue'
import SteamHero from './SteamHero.vue'
import type { DownloadInfo } from '../api'

const props = defineProps<{
  game: { title: string; scene: string; appid?: number; coverUrl?: string }
  state: 'preview' | 'launching' | 'running' | 'failed' | 'unknown'
  message: string
  mode?: 'launch' | 'download'
  download?: DownloadInfo
  complete?: boolean
  downloadBusy?: boolean
}>()
const emit = defineEmits<{ close: []; retry: []; play: []; pause: []; cancel: [] }>()
const panel = ref<HTMLElement>()
const labels = { preview:'Готово к запуску', launching: 'Запуск', running: 'Игра запущена', failed: 'Не удалось запустить', unknown:'Состояние недоступно' }
const progress = computed(() => props.complete ? 100 : props.download?.percent ?? null)
const status = computed(() => props.mode === 'download' ? props.state === 'failed' ? 'Не удалось запросить установку' : props.complete ? 'Установлено' : props.download?.status || 'Ожидание Steam' : labels[props.state])
const mb = (value: number | null | undefined) => value == null ? 'Недоступно' : (value / 1_000_000).toLocaleString('ru-RU', { maximumFractionDigits: 1 })
let downloadValuesLogged=false
watch(() => props.download, value => {
  if(downloadValuesLogged || props.mode!=='download' || props.game.appid!==15100 || value?.downloaded_bytes==null || !value.total_bytes) return
  downloadValuesLogged=true
  console.info(JSON.stringify({download_values:{stage:'vue',appid:15100,downloaded_bytes:value.downloaded_bytes,total_bytes:value.total_bytes,percent:progress.value,bytes_per_second:value.bytes_per_second,seconds_remaining:value.seconds_remaining,mb:[mb(value.downloaded_bytes),mb(value.total_bytes)]}}))
},{immediate:true,flush:'post'})
const eta = computed(() => {
  const seconds = props.download?.seconds_remaining
  if (seconds == null) return 'Недоступно'
  const minutes = Math.floor(seconds / 60)
  return `≈ ${Math.floor(minutes / 60) ? `${Math.floor(minutes / 60)} ч. ` : ''}${minutes % 60} мин. ${seconds % 60} сек.`
})
function focusAction() { void nextTick(() => { if(document.hasFocus()) panel.value?.querySelector<HTMLElement>('[data-nav]:not([disabled])')?.focus() }) }
function cycleFocus(event: KeyboardEvent) {
  const buttons = [...panel.value!.querySelectorAll<HTMLButtonElement>('[data-nav]:not([disabled])')]
  const index = buttons.indexOf(document.activeElement as HTMLButtonElement)
  buttons[(index + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length]?.focus()
}
onMounted(focusAction)
watch([() => props.state, () => !!props.download, () => !!props.complete], () => {if(props.state!=='running'||props.mode==='download') focusAction()})
watch(() => props.downloadBusy, value => {if(props.mode==='download' && !value) focusAction()})
onBeforeUnmount(() => { if (panel.value) panel.value.inert = true })
</script>

<template>
  <section ref="panel" :class="['launch-screen', `launch-screen--${state}`, {'launch-screen--download': mode === 'download'}]" data-nav-scope role="dialog" aria-modal="true" aria-labelledby="launch-game-title" @keydown.tab.prevent="cycleFocus">
    <div class="launch-screen-art" aria-hidden="true"><SteamHero v-if="game.appid" :appid="game.appid" /></div>
    <div class="launch-screen-content">
      <div class="launch-screen-cover" aria-hidden="true"><GameArt :scene="game.scene" :appid="game.appid" :image-url="game.coverUrl" :placeholder="!!game.appid" /></div>
      <h1 id="launch-game-title">{{ game.title }}</h1>
      <div class="launch-screen-status" role="status" aria-live="polite" aria-atomic="true">
        <div class="launch-screen-label"><span v-if="state === 'launching'" class="launch-spinner" aria-hidden="true" /><Icon v-else :name="state === 'running' ? 'check' : 'close'" :size="28" /><h2>{{ status }}</h2></div>
        <p>{{ message }}</p>
      </div>
      <div v-if="mode === 'download'" class="download-metrics">
        <div class="download-percentage">{{ progress === null ? 'Прогресс недоступен' : `${Math.floor(progress)}%` }}</div>
        <progress v-if="progress !== null" :value="progress" max="100" aria-label="Прогресс загрузки Steam" />
        <dl><div><dt>Скачано / всего МБ</dt><dd>{{ mb(download?.downloaded_bytes) }} / {{ mb(download?.total_bytes) }}</dd></div><div><dt>Скорость, МБ/с</dt><dd>{{ download?.bytes_per_second == null ? 'Недоступно' : `≈ ${mb(download.bytes_per_second)}` }}</dd></div><div><dt>Осталось</dt><dd>{{ eta }}</dd></div></dl>
      </div>
      <div class="launch-screen-actions" data-nav-row>
        <button v-if="mode === 'download' && download && !complete" class="launch-button" data-nav :disabled="downloadBusy" @click="emit('pause')">{{ download.status === 'Приостановлено' ? 'Продолжить' : 'Пауза' }}</button>
        <button v-if="mode === 'download' && !complete" class="launch-button" data-nav :disabled="downloadBusy" @click="emit('cancel')">Отменить установку</button>
        <button v-if="mode === 'download' && complete" class="launch-button" data-nav @click="emit('play')">Играть</button>
        <button v-if="state === 'preview' || state === 'failed'" class="launch-button" data-nav @click="emit('retry')">{{ state === 'preview' ? 'Играть' : 'Повторить' }}</button>
        <button :class="['launch-button', { 'launch-screen-back': state === 'failed' }]" data-nav @click="emit('close')">В библиотеку</button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.launch-screen{position:fixed;inset:0;z-index:30;isolation:isolate;display:grid;place-items:center;overflow-y:auto;padding:45px 6vw;background:#09151a;color:#f4f6ed}
.launch-screen-art{position:absolute;inset:0;z-index:-1;overflow:hidden}
.launch-screen-art>.game-art{width:100%;height:100%;opacity:.4;transform:scale(1.05);filter:blur(8px)}
.launch-screen-art::after{content:'';position:absolute;inset:0;background:radial-gradient(ellipse at 50% 25%,#172b2d70,#081315ed 85%)}
.launch-screen-content{display:flex;flex-direction:column;align-items:center;text-align:center;width:min(1100px,100%)}
.launch-screen-cover{width:clamp(160px,24vh,280px);height:clamp(160px,24vh,280px);position:relative;overflow:hidden;border-radius:22px;border:1px solid #d6e5cb40;box-shadow:0 20px 90px #0007;margin-bottom:32px}
.launch-screen-cover::after{content:'';position:absolute;inset:0;background:linear-gradient(0deg,#071714e8,transparent 70%)}
.launch-screen-cover>span{position:absolute;bottom:25px;left:15px;right:15px;z-index:1;font-size:23px;font-weight:600;letter-spacing:1.5px}
.launch-screen h1{font-size:clamp(32px,3.8vw,68px);font-weight:300;letter-spacing:.045em;line-height:1.2;overflow-wrap:anywhere}
.launch-screen-status{margin:30px 0 32px;max-width:780px;min-height:110px}
.launch-screen-label{display:flex;align-items:center;justify-content:center;gap:14px;color:var(--accent)}
.launch-screen h2{font-size:clamp(23px,2vw,34px);font-weight:450}
.launch-screen-status p{font-size:clamp(17px,1.3vw,23px);line-height:1.6;color:#c3d1c2;margin-top:16px}
.launch-screen--failed .launch-screen-label{color:#efb0a1}
.launch-spinner{display:block;width:25px;height:25px;border:2px solid #c4f46d35;border-top-color:var(--accent);border-radius:50%;animation:launch-spin 1.2s linear infinite}
.launch-screen-actions{display:flex;justify-content:center;gap:24px;flex-wrap:wrap}
.launch-screen-back{background:#e8f3e513;color:#e3edde;border:1px solid #e8f3e530}
.launch-screen-back:hover,.launch-screen-back:focus{background:#e8f3e525;color:#fff}
@keyframes launch-spin{to{transform:rotate(360deg)}}
.launch-screen--download .launch-screen-cover{width:clamp(100px,16vh,175px);height:clamp(100px,16vh,175px);margin-bottom:20px}
.launch-screen--download h1{font-size:clamp(28px,3vw,48px)}
.launch-screen--download .launch-screen-status{margin:18px 0;min-height:0}
.launch-screen--download .launch-screen-status p{font-size:16px;margin-top:12px}
.download-metrics{width:min(850px,100%);margin:0 0 25px}
.download-percentage{font-size:26px;margin:6px 0 12px;color:var(--accent);font-variant-numeric:tabular-nums}
.download-metrics progress{display:block;width:100%;height:8px;appearance:none;border:0;border-radius:8px;overflow:hidden;background:#d6e5cb20}
.download-metrics progress::-webkit-progress-bar{background:#d6e5cb20}.download-metrics progress::-webkit-progress-value{background:var(--accent)}.download-metrics progress::-moz-progress-bar{background:var(--accent)}
.download-metrics dl{display:grid;grid-template-columns:repeat(3,1fr);gap:20px;margin:20px 0 0;text-align:center}
.download-metrics dt{font-size:16px;color:#b1c2b2}.download-metrics dd{font-size:19px;font-variant-numeric:tabular-nums;margin:10px 0 0;color:#eef6e9}
@media(max-width:650px){.download-metrics dl{grid-template-columns:1fr;gap:12px}.download-metrics dl>div{display:flex;justify-content:space-between;gap:12px}.download-metrics dd{margin:0;font-size:16px}.download-metrics dt{font-size:14px}}
@media(max-height:700px){.launch-screen{padding:25px 6vw}.launch-screen-cover{margin-bottom:20px}.launch-screen-status{margin:20px 0;min-height:90px}}
@media(prefers-reduced-motion:reduce){.launch-spinner{animation:none}}
</style>
