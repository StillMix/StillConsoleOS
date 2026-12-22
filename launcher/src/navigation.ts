import { nextTick, onMounted, onUnmounted, ref } from 'vue'

export function useNavigation(back: () => void, changeSection: (direction: number) => void) {
  const connected = ref(false)
  let frame = 0
  let lastMove = 0
  let previousButtons: boolean[] = []
  let needsRelease = false
  function blurred() { needsRelease = true }

  function focus(element: HTMLElement | undefined) {
    element?.focus({ preventScroll: true })
    element?.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth' })
  }

  function move(dx: number, dy: number) {
    const current = document.activeElement as HTMLElement
    const grid = current?.closest('[data-virtual-grid]')
    if (grid && !grid.dispatchEvent(new CustomEvent('grid-navigate', { detail: { dx, dy }, cancelable: true }))) return
    const scope = document.querySelector<HTMLElement>('[data-nav-scope]:not([inert])') ?? document
    const buttons = [...scope.querySelectorAll<HTMLElement>('[data-nav]:not([disabled])')]
      .filter(el => el.getClientRects().length > 0 && !el.closest('[inert]'))
    if (!buttons.includes(current)) { buttons[0]?.focus(); return }
    const row = current.closest('[data-nav-row]')
    if (row) {
      const peers = buttons.filter(button => button.closest('[data-nav-row]') === row)
      if (dx) {
        focus(peers[peers.indexOf(current) + dx])
        return
      }
      const rows = [...scope.querySelectorAll('[data-nav-row]')]
      const target = rows[rows.indexOf(row) + dy]
      if (target) {
        const candidates = buttons.filter(button => button.closest('[data-nav-row]') === target)
        focus(candidates.find(button => button.getAttribute('aria-pressed') === 'true' || button.getAttribute('aria-selected') === 'true' || button.getAttribute('aria-current') === 'page') ?? candidates[0])
        return
      }
      if (document.querySelector('.library-screen')) return
    }
    const origin = current.getBoundingClientRect()
    const x = origin.x + origin.width / 2
    const y = origin.y + origin.height / 2
    let best: HTMLElement | undefined
    let score = Infinity
    for (const el of buttons) {
      if (el === current) continue
      const rect = el.getBoundingClientRect()
      const sx = rect.x + rect.width / 2 - x
      const sy = rect.y + rect.height / 2 - y
      const along = dx ? sx * dx : sy * dy
      const across = Math.abs(dx ? sy : sx)
      if (along <= 4) continue
      const candidate = along + across * 3
      if (candidate < score) { best = el; score = candidate }
    }
    focus(best)
  }

  function onKey(event: KeyboardEvent) {
    if (!document.hasFocus()) return
    const directions: Record<string, [number, number]> = {
      ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1],
    }
    const direction = directions[event.key]
    if (direction) { event.preventDefault(); move(...direction) }
    if (event.key === 'Escape' || event.key === 'Backspace') { event.preventDefault(); back() }
  }

  function poll(time: number) {
    const pad = navigator.getGamepads?.().find(p => p?.connected)
    connected.value = !!pad
    if (pad) {
      const pressed = pad.buttons.map(button => button.pressed)
      if (!document.hasFocus()) { needsRelease = true; previousButtons = pressed; frame = requestAnimationFrame(poll); return }
      if (needsRelease) {
        previousButtons = pressed
        if (pressed.some(Boolean) || pad.axes.some(axis => Math.abs(axis) > .55)) { frame = requestAnimationFrame(poll); return }
        needsRelease = false
      }
      if (pressed[0] && !previousButtons[0]) (document.activeElement as HTMLElement)?.click()
      if (pressed[1] && !previousButtons[1]) back()
      if (pressed[4] && !previousButtons[4]) changeSection(-1)
      if (pressed[5] && !previousButtons[5]) changeSection(1)
      const x = pressed[14] ? -1 : pressed[15] ? 1 : Math.abs(pad.axes[0] ?? 0) > .55 ? Math.sign(pad.axes[0]!) : 0
      const y = pressed[12] ? -1 : pressed[13] ? 1 : Math.abs(pad.axes[1] ?? 0) > .55 ? Math.sign(pad.axes[1]!) : 0
      if ((x || y) && time - lastMove > 190) { move(x, x ? 0 : y); lastMove = time }
      previousButtons = pressed
    } else previousButtons = []
    frame = requestAnimationFrame(poll)
  }

  onMounted(() => {
    window.addEventListener('keydown', onKey)
    window.addEventListener('blur', blurred)
    frame = requestAnimationFrame(poll)
    void nextTick(() => (document.querySelector<HTMLElement>('[data-initial]') ?? document.querySelector<HTMLElement>('nav button.active'))?.focus())
  })
  onUnmounted(() => { window.removeEventListener('keydown', onKey); window.removeEventListener('blur', blurred); cancelAnimationFrame(frame) })
  return { connected }
}
