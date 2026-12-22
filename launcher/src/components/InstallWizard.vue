<script setup lang="ts">
import { nextTick, onMounted, onUnmounted, ref } from 'vue'
import { cancelInstall, confirmInstall, planInstall, InstallRequestError } from '../api'
import type { InstallPlan } from '../api'
import type { LibraryGame } from '../library'
import GameArt from './GameArt.vue'
import SteamHero from './SteamHero.vue'

const props = defineProps<{ game: LibraryGame }>()
const emit = defineEmits<{ close: []; started: [status: 'requested' | 'steam_required', plan:InstallPlan] }>()
const panel = ref<HTMLElement>()
const plan = ref<InstallPlan>()
const busy = ref(false)
const confirming = ref(false)
const error = ref('')
let alive = true
let submitted = false
const gb = (bytes: number | null) => bytes === null ? 'Недоступно' : `${(bytes / 1_000_000_000).toLocaleString('ru-RU', { maximumFractionDigits: 2 })} ГБ`
async function prepare(folder?: number) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  const selectedDisk = (document.activeElement as HTMLElement)?.dataset.disk
  try {
    let result = await planInstall(props.game.appid, folder)
    while (alive && result.status === 'preparing') {
      plan.value = result
      await new Promise(resolve => setTimeout(resolve, 150))
      if (!alive) break
      result = await planInstall(props.game.appid, result.folder, result.ticket)
    }
    if (!alive) { void cancelInstall(result).catch(console.error); return }
    plan.value = result
  } catch (reason) {
    console.error('Install preparation', reason)
    if (alive) error.value = reason instanceof InstallRequestError ? reason.message : 'Не удалось подготовить установку'
  } finally {
    busy.value = false
    if (alive) void nextTick(() => panel.value?.querySelector<HTMLElement>(selectedDisk ? `[data-disk="${selectedDisk}"]` : '[data-nav]:not([disabled])')?.focus())
  }
}
async function install() {
  if (busy.value || submitted) return
  if (!plan.value) { await prepare(); return }
  if (!plan.value.can_install || error.value) return
  busy.value = confirming.value = true
  try {
    const status = await confirmInstall(plan.value)
    submitted = true
    if (alive) emit('started', status, plan.value)
  } catch (reason) {
    console.error('Install confirmation', reason)
    if (alive) error.value = reason instanceof InstallRequestError ? reason.message : 'Не удалось начать установку'
  } finally {
    busy.value = confirming.value = false
    if (alive && !submitted) void nextTick(() => panel.value?.querySelector<HTMLElement>('[data-nav]:not([disabled])')?.focus())
  }
}
function cycle(event: KeyboardEvent) {
  const buttons = [...panel.value!.querySelectorAll<HTMLButtonElement>('[data-nav]:not([disabled])')]
  const index = buttons.indexOf(document.activeElement as HTMLButtonElement)
  buttons[(index + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length]?.focus()
}
onMounted(() => { void nextTick(() => panel.value?.querySelector<HTMLElement>('[data-nav]:not([disabled])')?.focus()) })
onUnmounted(() => {
  alive = false
  if (plan.value && !submitted) void cancelInstall(plan.value).catch(reason => console.error('Install cancellation', reason))
})
</script>

<template>
  <section ref="panel" class="install-wizard" data-nav-scope role="dialog" aria-modal="true" aria-labelledby="install-title" @keydown.tab.prevent="cycle">
    <SteamHero class="install-hero" :appid="game.appid" />
    <div class="install-content">
      <div class="install-cover"><GameArt :scene="game.scene" :appid="game.appid" :image-url="game.coverUrl" placeholder /></div>
      <h1 id="install-title">{{ game.title }}</h1>
      <p class="install-status" role="status">{{ error || (busy ? confirming ? 'Начинаем установку…' : 'Подготовка…' : plan ? 'Выберите диск' : 'Готово к установке') }}</p>
      <template v-if="plan">
        <div class="install-disks" data-nav-row role="radiogroup" aria-label="Диск установки">
          <button v-for="disk in plan.disks" :key="disk.index" data-nav :data-disk="disk.index" role="radio" :aria-checked="plan.folder === disk.index" :disabled="busy || !disk.mounted" :class="{ selected: plan.folder === disk.index }" @click="prepare(disk.index)"><strong>{{ disk.label }}</strong><span>{{ disk.mounted ? `${gb(disk.free_bytes)} свободно` : 'Недоступен' }}</span></button>
        </div>
        <p class="install-size">{{ plan.required_bytes === null ? 'Размер уточняется…' : `Необходимо ${gb(plan.required_bytes)}` }}</p>
        <p v-if="plan.status === 'ready' && !plan.can_install" class="install-status">Недостаточно места</p>
      </template>
      <div class="install-actions" data-nav-row>
        <button v-if="error" class="launch-button" data-nav :disabled="busy" @click="prepare(plan?.folder)">Повторить</button>
        <button v-else class="launch-button" data-nav :disabled="busy || (!!plan && !plan.can_install)" @click="install">Установить</button>
        <button class="launch-button install-back" data-nav :disabled="confirming" @click="emit('close')">Назад</button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.install-wizard{position:fixed;inset:0;z-index:30;isolation:isolate;display:grid;place-items:center;overflow-y:auto;padding:35px 6vw;background:#09151a;color:#f4f6ed}
.install-hero{position:absolute;inset:0;z-index:-1;opacity:.35}
.install-content{width:min(900px,100%);display:flex;flex-direction:column;align-items:center;text-align:center}
.install-cover{width:140px;height:210px;border-radius:12px;overflow:hidden;box-shadow:0 12px 50px #0007;margin-bottom:24px}
h1{font-size:clamp(28px,3vw,48px);font-weight:300;letter-spacing:.025em}
.install-status{font-size:20px;min-height:28px;margin:20px 0;color:#d4dfd1}
.install-disks{display:flex;flex-wrap:wrap;justify-content:center;gap:18px;margin:10px 0 20px}
.install-disks button{display:flex;flex-direction:column;gap:8px;text-align:left;background:#e8f3e509;border:1px solid #e8f3e533;border-radius:12px;padding:18px 24px;min-width:220px}
.install-disks .selected{background:#c4f46d15;border-color:var(--accent)}
.install-disks strong{font-size:20px;font-weight:500}.install-disks span,.install-size{font-size:17px;color:#b8c8b7}
.install-actions{display:flex;gap:24px;flex-wrap:wrap;justify-content:center;margin-top:30px}
.install-back{background:#e8f3e513;color:#e3edde;border:1px solid #e8f3e530}
button:disabled{opacity:.45;cursor:default}
</style>
