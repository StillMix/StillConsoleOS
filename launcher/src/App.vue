<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import Icon from './components/Icon.vue'
import GameArt from './components/GameArt.vue'
import LaunchScreen from './components/LaunchScreen.vue'
import VirtualGameGrid from './components/VirtualGameGrid.vue'
import InstallWizard from './components/InstallWizard.vue'
import SteamHero from './components/SteamHero.vue'
import { useNavigation } from './navigation'
import { getGames, launchGame, gameState, controlDownload } from './api'
import type { InstallPlan } from './api'
import type { LibraryGame } from './library'

type Section = 'library' | 'store' | 'settings' | 'profile'
const sections: { id: Section; label: string; icon: string }[] = [
  { id: 'library', label: 'Библиотека', icon: 'library' },
  { id: 'store', label: 'Магазин', icon: 'store' },
  { id: 'settings', label: 'Настройки', icon: 'settings' },
  { id: 'profile', label: 'Профиль', icon: 'profile' },
]
const demoGames = [
  { id: 'orbit', title: 'LUNAR ECHO', subtitle: 'За пределами знакомого', genre: 'Приключение', hours: 12, installed: true, favorite: true, price: '1 490 ₽', color: '#b5d2c9' },
  { id: 'neon', title: 'NEON DRIVE', subtitle: 'Город засыпает. Ты — нет.', genre: 'Гонки', hours: 8, installed: true, favorite: true, price: '990 ₽', color: '#eba4c9' },
  { id: 'forest', title: 'EVERGREEN', subtitle: 'У каждого леса есть история', genre: 'Исследование', hours: 3, installed: true, favorite: false, price: '790 ₽', color: '#c4d6aa' },
  { id: 'dune', title: 'DUST & DAWN', subtitle: 'Найди свой путь', genre: 'Приключение', hours: 0, installed: false, favorite: true, price: '1 290 ₽', color: '#efc3a0' },
  { id: 'peak', title: 'NORTHBOUND', subtitle: 'Только вперёд и выше', genre: 'Симулятор', hours: 6, installed: true, favorite: false, price: '890 ₽', color: '#b5d0e6' },
  { id: 'haven', title: 'LITTLE HAVEN', subtitle: 'Место, куда хочется вернуться', genre: 'Уютная игра', hours: 0, installed: false, favorite: false, price: '690 ₽', color: '#f0ce99' },
]
const section = ref<Section>('library')
const games = shallowRef<LibraryGame[]>([])
const collection = ref<InstanceType<typeof VirtualGameGrid>>()
const loadingLibrary = ref(true)
const ownedAvailable = ref(false)
const ownershipLimitation = ref('')
const telemetryError = ref('')
const libraryError = ref('')
const launchingAppid = ref<number | null>(null)
const launchScreenVisible = ref(false)
const launchSession = ref<{ game: LibraryGame; state: 'preview' | 'launching' | 'running' | 'failed' | 'unknown'; message: string } | null>(null)
const activeRun=ref<{game:LibraryGame; attempt:number; tab:string; version:number}|null>(null)
let runTimer:ReturnType<typeof setInterval>
let pollingRun=false
let launchTrigger: HTMLElement | null = null
const downloadScreenVisible = ref(false)
const downloadSession = ref<LibraryGame | null>(null)
const installError = ref('')
const installWizardGame = ref<LibraryGame | null>(null)
const installNote = ref('')
const requestedInstalls = ref(new Set<number>())
const installPlans = new Map<number,InstallPlan>()
const cancelledInstalls = new Set<number>()
const downloadBusy = ref(false)
const downloadActionMessage = ref('')
let accountId: string | null = null
let accountVersion = 0
const modalVisible = computed(() => launchScreenVisible.value || downloadScreenVisible.value || !!installWizardGame.value)
const downloadGame = computed(() => games.value.find(game => game.appid === downloadSession.value?.appid) ?? downloadSession.value)
const downloadInfo = computed(() => {
  const info = downloadGame.value?.download
  return info && telemetryError.value ? { ...info, bytes_per_second:null, seconds_remaining:null, limitation:telemetryError.value } : info
})
const downloadComplete = computed(() => !!downloadGame.value?.installed && !downloadInfo.value && !telemetryError.value && !libraryError.value)
const filter = ref('Установлено')
const filters = ['Установлено', 'Моя библиотека']
const visibleGames = computed(() => games.value.filter(game => filter.value === 'Установлено' ? game.installed || !!game.download : game.owned || game.libraryCached))
const selectedId = ref<string | null>(null)
const selectedGame = computed(() => visibleGames.value.find(game => game.id === selectedId.value))
watch(visibleGames, list => {
  if (!list.some(game => game.id === selectedId.value)) selectedId.value = list[0]?.id ?? null
})
const libraryMessage = computed(() => loadingLibrary.value ? 'Загрузка библиотеки' : libraryError.value || (filter.value === 'Моя библиотека' && !ownedAvailable.value) ? 'Библиотека недоступна' : 'Библиотека пуста')
const libraryDescription = computed(() => {
  if (loadingLibrary.value) return 'Читаем данные Steam…'
  if (libraryError.value) return libraryError.value
  if (filter.value === 'Моя библиотека' && !ownedAvailable.value) return ownershipLimitation.value
  return filter.value === 'Установлено' ? 'Установленные и скачиваемые игры Steam появятся здесь.' : 'Steam не вернул принадлежащих аккаунту игр.'
})
const toast = ref('')
let toastTimer: ReturnType<typeof setTimeout>
const now = ref(new Date())
let clockTimer: ReturnType<typeof setInterval>
let libraryTimer: ReturnType<typeof setInterval>
let catalogRequest = false
const loggedDetails = new Set<string>()
function detail(label: string, value: unknown) {
  const key = `${label}:${String(value)}`
  if (!loggedDetails.has(key)) { console.warn(label, value); loggedDetails.add(key) }
  if (loggedDetails.size > 64) loggedDetails.clear()
}
watch(() => downloadInfo.value?.limitation, value => { if (value) detail('Steam download limitation', value) })
const time = computed(() => now.value.toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' }))
const sound = ref(true)
const notifications = ref(true)
const performance = ref(false)
const settings = computed(() => [
  { id: 'sound', icon: 'volume', title: 'Звуки интерфейса', description: 'Звуковое сопровождение навигации', value: sound.value },
  { id: 'notifications', icon: 'bell', title: 'Уведомления', description: 'События игр и достижения', value: notifications.value },
  { id: 'performance', icon: 'display', title: 'Режим производительности', description: 'Предпочитать частоту кадров качеству', value: performance.value },
])
function notify(message: string) {
  toast.value = message
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => { toast.value = '' }, 4200)
}
function openSection(id: Section, focusContent = false) {
  if (modalVisible.value) return
  section.value = id
  if (focusContent) {
    if (id === 'library') focusSelectedGame()
    else void nextTick(() => document.querySelector<HTMLElement>('main [data-nav]')?.focus())
  }
}
async function loadLibrary(quiet = false) {
  if (catalogRequest) return
  catalogRequest = true
  if (!quiet) loadingLibrary.value = true
  let accountChanged = false
  try {
    const catalog = await getGames()
    const nextAccount = catalog.account_id ?? null
    if (accountId !== nextAccount) {
      accountChanged = true
      accountId = nextAccount
      accountVersion++
      selectedId.value = null
      requestedInstalls.value.clear()
      installPlans.clear(); cancelledInstalls.clear(); downloadActionMessage.value=''
      launchScreenVisible.value = downloadScreenVisible.value = false
      launchSession.value = downloadSession.value = null
      activeRun.value=null
      launchingAppid.value = null
      installWizardGame.value = null
      installNote.value = ''
      installError.value = ''
    }
    ownedAvailable.value = catalog.owned_available
    if (catalog.limitation) detail('Steam catalog limitation', catalog.limitation)
    ownershipLimitation.value = catalog.limitation ? catalog.owned_available ? 'Часть библиотеки недоступна' : 'Войдите в Steam, чтобы увидеть библиотеку' : ''
    libraryError.value = ''
    telemetryError.value = ''
    const previous = new Map(games.value.map(game => [game.appid, game]))
    const updated = catalog.games.map(game => ({
      id: String(game.appid), appid: game.appid, title: game.name,
      subtitle: game.download?.status || (game.installed ? 'Установлено в Steam' : game.owned ? 'В библиотеке Steam' : 'Доступность проверяет Steam'), scene: 'orbit', color: '#b5d2c9', installed: game.installed, owned: game.owned === true, libraryCached:game.library_cached === true, download: game.download, coverUrl:game.cover_url, liveArtwork:catalog.source === 'steam-ui-vm-dev',
    })).map(game => {
      const old = previous.get(game.appid)
      return old && JSON.stringify(old) === JSON.stringify(game) ? old : game
    })
    if (updated.length !== games.value.length || updated.some((game, index) => game !== games.value[index])) games.value = updated
    for (const game of games.value) if (game.installed && !game.download) requestedInstalls.value.delete(game.appid)
    for (const game of games.value) if (cancelledInstalls.has(game.appid) && !game.download) {
      cancelledInstalls.delete(game.appid); requestedInstalls.value.delete(game.appid); installPlans.delete(game.appid)
      if(downloadSession.value?.appid===game.appid && downloadScreenVisible.value) {
        downloadScreenVisible.value=false; downloadSession.value=null; selectedId.value=game.id
        if(document.hasFocus()) focusSelectedGame()
      }
    }
  } catch (error) {
    detail('Steam catalog error', error)
    if (!quiet) games.value = []
    telemetryError.value = 'Данные загрузки не обновлены'
    libraryError.value = 'Не удалось обновить библиотеку'
  } finally {
    loadingLibrary.value = false
    catalogRequest = false
    await nextTick()
    if ((!quiet || accountChanged) && !modalVisible.value && section.value === 'library' && (document.activeElement === document.body || document.activeElement?.matches('nav button.active'))) focusSelectedGame()
  }
}
async function activateGame(game: LibraryGame) {
  if (!game.installed && !game.download && !requestedInstalls.value.has(game.appid)) {
    launchTrigger = document.activeElement as HTMLElement
    installWizardGame.value = { ...game }
    return
  }
  if (game.download || requestedInstalls.value.has(game.appid) || !game.installed) {
    launchTrigger = document.activeElement as HTMLElement
    downloadSession.value = { ...game }
    installError.value = ''
    installNote.value = ''
    downloadActionMessage.value=''
    downloadScreenVisible.value = true
    return
  }
  launchTrigger=document.activeElement as HTMLElement
  launchSession.value={game:{...game},state:'preview',message:''}
  launchScreenVisible.value=true
}
async function pollRun() {
  const run=activeRun.value
  if(!run || pollingRun) return
  pollingRun=true
  try {
    const state=await gameState(run.game.appid)
    if(activeRun.value!==run || state.attempt!==run.attempt || run.version!==accountVersion) return
    if(state.state==='exited') {
      if(installWizardGame.value || downloadScreenVisible.value || (launchScreenVisible.value && launchSession.value?.game.appid!==run.game.appid)) return
      activeRun.value=null
      launchScreenVisible.value=false
      launchSession.value=null
      launchingAppid.value=null
      section.value='library'; filter.value=run.tab; selectedId.value=run.game.id
      await nextTick(); if(document.hasFocus()) focusSelectedGame()
    } else if(launchSession.value?.game.appid===run.game.appid) {
      if(state.state==='running') {launchSession.value.state='running';launchSession.value.message=''}
      else if(state.state==='failed') {activeRun.value=null;launchSession.value.state='failed';launchSession.value.message='Проверьте Steam'}
      else if(launchSession.value.state==='running') {launchSession.value.state='launching';launchSession.value.message='Ожидание данных Steam'}
    }
  } catch(error) {
    detail('Game lifecycle unavailable',error)
    if(launchSession.value?.state==='running') {launchSession.value.state='unknown';launchSession.value.message=''}
  } finally {pollingRun=false}
}
async function startGame(game:LibraryGame) {
  if(activeRun.value?.game.appid===game.appid) {void pollRun();return}
  if (launchingAppid.value !== null) return
  if (!launchScreenVisible.value) launchTrigger = document.activeElement as HTMLElement
  toast.value = ''
  launchSession.value = { game: { ...game }, state: 'launching', message: 'Ожидание Steam…' }
  launchScreenVisible.value = true
  launchingAppid.value = game.appid
  const version = accountVersion
  try {
    const attempt=await launchGame(game.appid)
    if (version !== accountVersion) return
    activeRun.value={game:{...game},attempt,tab:filter.value,version}
    await pollRun()
  } catch (error) {
    detail('Steam launch error', error)
    if (version !== accountVersion || !launchSession.value) return
    launchSession.value.state = 'failed'
    launchSession.value.message = 'Проверьте Steam и повторите попытку'
  } finally {
    if (version === accountVersion) launchingAppid.value = null
  }
}
function installationStarted(status: 'requested' | 'steam_required', plan:InstallPlan) {
  const game = installWizardGame.value
  if (!game) return
  installWizardGame.value = null
  requestedInstalls.value.add(game.appid)
  installPlans.set(game.appid,plan)
  downloadActionMessage.value=''
  downloadSession.value = game
  installNote.value = status === 'steam_required' ? 'Подтвердите запрос Steam' : 'Ожидание загрузки Steam'
  installError.value = ''
  downloadScreenVisible.value = true
  void loadLibrary(true)
}
async function changeDownload(action:'pause'|'resume'|'cancel') {
  const game=downloadGame.value, version=accountVersion
  if(!game || downloadBusy.value || downloadComplete.value) return
  downloadBusy.value=true; downloadActionMessage.value=''
  try {
    const result=await controlDownload(game.appid,action,installPlans.get(game.appid))
    if(version!==accountVersion) return
    if(action==='cancel') cancelledInstalls.add(game.appid)
    downloadActionMessage.value=['pending','cancelling'].includes(result.status) ? 'Ожидание Steam' : ''
    await loadLibrary(true)
  } catch(error) {
    detail('Steam download control',error)
    if(version===accountVersion) downloadActionMessage.value=error instanceof Error ? error.message : 'Steam не подтвердил действие'
  } finally {downloadBusy.value=false}
}
function retryInstall(game: LibraryGame) {
  requestedInstalls.value.delete(game.appid)
  downloadScreenVisible.value = false
  installWizardGame.value = { ...game }
}
function playDownloadedGame() {
  const game = downloadGame.value
  if (!game || !downloadComplete.value) return
  downloadScreenVisible.value = false
  void startGame(game)
}
function closeLaunchScreen() {
  installWizardGame.value = null
  launchScreenVisible.value = false
  downloadScreenVisible.value = false
  void nextTick(() => {
    if (launchTrigger?.isConnected && !launchTrigger.closest('[inert]')) launchTrigger.focus({ preventScroll: true })
    else focusSelectedGame()
  })
}
function focusSelectedGame() {
  void nextTick(() => {
    if (filter.value === 'Моя библиотека' && collection.value) void collection.value.focusSelected()
    else (document.querySelector<HTMLElement>('.library-tile.is-selected') ?? document.querySelector<HTMLElement>('main [data-nav]'))?.focus()
  })
}
function focusLibraryTab() {
  document.querySelector<HTMLElement>('.library-filters [aria-selected=true]')?.focus()
}
function windowFocused() {
  void pollRun()
  if(!modalVisible.value && section.value==='library') focusSelectedGame()
}
function toggleSetting(id: string) {
  if (id === 'sound') sound.value = !sound.value
  if (id === 'notifications') notifications.value = !notifications.value
  if (id === 'performance') performance.value = !performance.value
}
const { connected } = useNavigation(
  () => { if (modalVisible.value) { closeLaunchScreen(); return }; if (toast.value) { toast.value = ''; return }; openSection('library'); focusSelectedGame() },
  direction => { const index = sections.findIndex(item => item.id === section.value); openSection(sections[(index + direction + sections.length) % sections.length]!.id, true) },
)
onMounted(() => { clockTimer = setInterval(() => { now.value = new Date() }, 1000); void loadLibrary(); libraryTimer = setInterval(() => { if (section.value === 'library' || downloadScreenVisible.value) void loadLibrary(true) }, 2500);runTimer=setInterval(()=>{void pollRun()},1000);window.addEventListener('focus',windowFocused);document.addEventListener('visibilitychange',pollRun) })
onUnmounted(() => { clearInterval(clockTimer); clearInterval(libraryTimer); clearTimeout(toastTimer);clearInterval(runTimer);window.removeEventListener('focus',windowFocused);document.removeEventListener('visibilitychange',pollRun) })
</script>

<template>
  <div :class="['console-shell', { 'library-open': section === 'library' }]">
    <div v-if="section === 'library' && selectedGame" class="library-backdrop" aria-hidden="true">
      <Transition name="backdrop"><SteamHero :key="selectedGame.id" :appid="selectedGame.appid" /></Transition>
    </div>
    <div class="main-shell" :inert="modalVisible" :aria-hidden="modalVisible ? 'true' : undefined">
      <header class="console-header">
        <div class="console-brand" aria-label="StillConsole"><img src="/favicon.svg" alt="" width="40" height="40" /><span>still<span>console</span></span></div>
        <nav class="console-nav" data-nav-row aria-label="Главное меню">
          <button v-for="item in sections" :key="item.id" data-nav :class="{ active: section === item.id }" :aria-current="section === item.id ? 'page' : undefined" @click="openSection(item.id)"><Icon :name="item.icon" :size="22" /><span>{{ item.label }}</span></button>
        </nav>
        <div class="console-status"><span :class="['controller-indicator', { connected }]" :aria-label="connected ? 'Геймпад подключён' : 'Клавиатура активна'" :title="connected ? 'Геймпад подключён' : 'Клавиатура активна'"><Icon name="gamepad" :size="27" /></span><time>{{ time }}</time></div>
      </header>
      <main :key="section" :class="{ 'library-screen': section === 'library', 'library-screen--collection': section === 'library' && filter === 'Моя библиотека' }">
        <template v-if="section === 'library'">
          <div class="library-filters" data-nav-row role="tablist" aria-label="Библиотека Steam"><button v-for="item in filters" :key="item" data-nav role="tab" :class="{ selected: filter === item }" :aria-selected="filter === item" @focus="filter = item" @click="filter = item">{{ item }}</button></div>
          <p v-if="visibleGames.length && (libraryError || (filter === 'Моя библиотека' && ownershipLimitation))" class="library-limitation">{{ libraryError || ownershipLimitation }}</p>
          <VirtualGameGrid v-if="visibleGames.length && filter === 'Моя библиотека'" :key="accountVersion" ref="collection" :games="visibleGames" :selected-id="selectedId" @select="selectedId = $event" @activate="activateGame" @up="focusLibraryTab" />
          <div v-else-if="visibleGames.length" class="game-ribbon" data-nav-row role="group" aria-label="Библиотека игр">
            <button v-for="game in visibleGames" :key="game.id" data-nav :data-initial="game.id === selectedGame?.id ? '' : undefined" :class="['library-tile', { 'is-selected': game.id === selectedGame?.id }]" :aria-label="game.title" :aria-pressed="game.id === selectedGame?.id" @focus="selectedId = game.id" @click="selectedId = game.id; activateGame(game)">
              <span class="tile-art"><GameArt :scene="game.scene" :image-url="game.coverUrl" :appid="game.appid" placeholder lazy /></span><span class="tile-title" :style="{ color: game.color }">{{ game.title }}</span>
              <span v-if="game.download" class="tile-download"><span>{{ game.download.percent === null ? game.download.status : `${Math.floor(game.download.percent)}%` }}</span><span class="tile-download-track" role="progressbar" aria-label="Скачивание Steam" :aria-valuenow="game.download.percent ?? undefined" aria-valuemin="0" aria-valuemax="100" :aria-valuetext="game.download.percent === null ? 'Steam не предоставил прогресс' : undefined"><i v-if="game.download.percent !== null" :style="{width:`${game.download.percent}%`}" /></span></span>
            </button>
          </div>
          <section v-if="selectedGame && filter === 'Установлено'" class="selected-game" aria-label="Выбранная игра">
            <Transition name="game-details" mode="out-in"><div :key="selectedGame.id" class="selected-game-copy" aria-live="polite" aria-atomic="true"><h1>{{ selectedGame.title }}</h1><p>{{ selectedGame.subtitle }}</p></div></Transition>
            <div class="launch-row" data-nav-row><button class="launch-button" data-nav :aria-disabled="launchingAppid !== null" :aria-busy="launchingAppid !== null" @click="selectedGame.installed && !selectedGame.download ? startGame(selectedGame) : activateGame(selectedGame)"><Icon :name="selectedGame.download || !selectedGame.installed ? 'download' : 'play'" :size="25" />{{ selectedGame.download ? 'Загрузка' : !selectedGame.installed ? 'Установить' : launchingAppid !== null ? 'Запускаем…' : 'Играть' }}</button></div>
          </section>
          <section v-else-if="!selectedGame" class="selected-game library-state" aria-live="polite" :aria-busy="loadingLibrary">
            <div class="selected-game-copy"><h1>{{ libraryMessage }}</h1><p>{{ libraryDescription }}</p></div>
            <div v-if="!loadingLibrary" class="launch-row" data-nav-row><button class="launch-button" data-nav @click="loadLibrary()">Обновить</button></div>
          </section>
        </template>

        <template v-else-if="section === 'store'">
          <div class="page-heading"><div><p class="eyebrow">НАВСТРЕЧУ НОВЫМ МИРАМ</p><h1>Найди свою следующую игру<span>.</span></h1></div><span class="heading-note">Тестовый каталог</span></div>
          <div class="store-banner"><GameArt scene="dune" /><div><span class="eyebrow">ВЫБОР STILL</span><h2>Большие истории.<br />Новые впечатления.</h2><p>Небольшая коллекция миров, в которых хочется остаться.</p></div></div>
          <div class="section-heading"><div class="section-title"><h2>Стоит открыть</h2><span class="count">6</span></div><span class="muted">Подобрано для тебя</span></div>
          <div class="store-grid"><button v-for="game in demoGames" :key="game.id" class="game-card store-card" data-nav @click="notify(`${game.title} · тестовый магазин. Покупки пока недоступны.`)"><div class="cover"><GameArt :scene="game.id" /><span class="cover-title" :style="{ color: game.color }">{{ game.title }}</span></div><div class="game-info"><strong>{{ game.title }}</strong><span class="price">{{ game.price }}</span></div><div class="game-meta">{{ game.subtitle }}</div></button></div>
        </template>

        <template v-else-if="section === 'settings'">
          <div class="page-heading"><div><p class="eyebrow">ВСЁ ПОД ТВОИМ КОНТРОЛЕМ</p><h1>Устройся поудобнее<span>.</span></h1></div></div>
          <div class="settings-layout"><section class="settings-panel"><h2>Настройки оболочки</h2><p class="muted">Демонстрационные параметры на время сеанса</p><button v-for="item in settings" :key="item.id" class="setting-row" data-nav role="switch" :aria-checked="item.value" @click="toggleSetting(item.id)"><span class="setting-icon"><Icon :name="item.icon" /></span><span class="setting-copy"><strong>{{ item.title }}</strong><small>{{ item.description }}</small></span><span :class="['switch', { on: item.value }]"><i /></span></button><div class="settings-note">Параметры демонстрируют интерфейс и пока не меняют настройки системы.</div></section><section class="controls-panel"><span class="setting-icon"><Icon name="gamepad" :size="30" /></span><h2>Играй как удобно</h2><p>Клавиатура и стандартный геймпад.<br />Для подключения нажми кнопку на геймпаде.</p><dl><div><dt>Перемещение</dt><dd>↑ ↓ ← → / D-pad</dd></div><div><dt>Выбрать</dt><dd>Enter / A</dd></div><div><dt>Назад</dt><dd>Esc / B</dd></div><div><dt>Смена раздела</dt><dd>LB / RB</dd></div></dl><span class="connection-label"><span :class="['status-light', { connected }]" />{{ connected ? 'Геймпад подключён' : 'Ожидание геймпада' }}</span></section></div>
        </template>

        <template v-else>
          <div class="page-heading"><div><p class="eyebrow">ТВОИ ИГРЫ. ТВОЯ ИСТОРИЯ.</p><h1>Хорошо быть собой<span>.</span></h1></div><span class="heading-note">Локальный демо-профиль</span></div>
          <section class="profile-banner"><div class="profile-avatar">S</div><div><span class="eyebrow">ИГРОК ПЕРВОГО УРОВНЯ</span><h2>Still Player</h2><p>Ещё одна история начинается с тебя.</p></div><span class="profile-badge"><Icon name="gamepad" :size="28" /> С нами с самого начала</span></section>
          <div class="stats-grid"><article><Icon name="library" /><strong>6</strong><span>игр в коллекции</span></article><article><Icon name="clock" /><strong>29<span> ч.</span></strong><span>в любимых мирах</span></article><article><Icon name="trophy" /><strong>12</strong><span>достижений</span></article></div>
          <div class="section-heading"><h2>Недавно в игре</h2><span class="muted">Тестовая активность</span></div><div class="recent-games"><button v-for="game in demoGames.filter(item => item.hours > 0).slice(0, 3)" :key="game.id" class="recent-game" data-nav @click="notify(`${game.title} · демо-активность профиля`)"><div class="recent-art"><GameArt :scene="game.id" /></div><span><strong>{{ game.title }}</strong><small>{{ game.hours }} ч. в игре</small></span><Icon name="play" /></button></div>
        </template>
      </main>
      <footer v-if="section !== 'library'" class="footer"><span class="footer-brand">STILL<span> / </span>MAKE TIME TO PLAY</span><div class="input-hints"><span><kbd>↑↓←→</kbd> Навигация</span><span><kbd class="key-a">A</kbd><span class="keyboard-alt">Enter</span> Выбрать</span><span><kbd class="key-b">B</kbd><span class="keyboard-alt">Esc</span> Назад</span></div></footer>
    </div>
    <Transition name="launch-view"><LaunchScreen v-if="launchScreenVisible && launchSession" :game="launchSession.game" :state="launchSession.state" :message="launchSession.message" @close="closeLaunchScreen" @retry="startGame(launchSession.game)" /></Transition>
    <Transition name="launch-view"><InstallWizard v-if="installWizardGame" :key="installWizardGame.appid" :game="installWizardGame" @close="closeLaunchScreen" @started="installationStarted" /></Transition>
    <Transition name="launch-view"><LaunchScreen v-if="downloadScreenVisible && downloadGame" :game="downloadGame" :state="installError ? 'failed' : downloadComplete ? 'running' : 'launching'" :message="downloadActionMessage || installError || telemetryError || (downloadInfo ? downloadInfo.limitation ? 'Часть данных загрузки недоступна' : '' : downloadComplete ? 'Можно играть' : installNote || 'Ожидание данных Steam')" mode="download" :download="downloadInfo" :complete="downloadComplete" :download-busy="downloadBusy" @pause="changeDownload(downloadInfo?.status === 'Приостановлено' ? 'resume' : 'pause')" @cancel="changeDownload('cancel')" @close="closeLaunchScreen" @retry="retryInstall(downloadGame)" @play="playDownloadedGame" /></Transition>
    <Transition name="toast"><div v-if="toast" class="notification" role="status"><Icon name="gamepad" /><span>{{ toast }}</span><button aria-label="Закрыть уведомление" @click="toast = ''"><Icon name="close" :size="18" /></button></div></Transition>
  </div>
</template>
