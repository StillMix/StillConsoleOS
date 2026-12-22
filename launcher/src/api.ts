export interface InstalledGame {
  appid: number
  name: string
  installed: boolean
  owned?: boolean
  library_cached?: boolean
  cover_url?: string
  download?: DownloadInfo
}
export interface DownloadInfo {
  status: string
  downloaded_bytes: number | null
  total_bytes: number | null
  percent: number | null
  bytes_per_second: number | null
  seconds_remaining: number | null
  limitation: string
}
export interface LibraryCatalog { games: InstalledGame[]; owned_available: boolean; local_available: boolean; account_id: string | null; limitation: string | null; source?: string }

export interface InstallPlan {
  status: 'preparing' | 'ready'; appid: number; ticket: string; folder: number; required_bytes: number | null; available_bytes: number | null; can_install: boolean
  disks: { index: number; label: string; mounted: boolean; free_bytes: number | null }[]
}
export class InstallRequestError extends Error {}
async function installRequest(appid: number, action: string, body: object) {
  const response = await fetch(`/api/games/${appid}/install/${action}`, {
    method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(body), signal:AbortSignal.timeout(12_000),
  })
  const data = await response.json().catch(() => null)
  if (!response.ok || data?.appid !== appid) {
    console.error('Steam installation', { appid, action, status:response.status, data })
    throw new InstallRequestError(typeof data?.error === 'string' && data.error.length <= 80 ? data.error : 'Steam не ответил')
  }
  return data
}
export async function planInstall(appid: number, folder?: number, ticket?: string): Promise<InstallPlan> {
  const plan = await installRequest(appid, 'plan', { folder, ticket })
  if (!Array.isArray(plan.disks) || typeof plan.ticket !== 'string' || !Number.isInteger(plan.folder) ||
    !['preparing', 'ready'].includes(plan.status) ||
    (plan.status === 'ready' && (!Number.isSafeInteger(plan.required_bytes) || plan.required_bytes <= 0 || !Number.isSafeInteger(plan.available_bytes))) ||
    (plan.status === 'preparing' && plan.can_install !== false) ||
    typeof plan.can_install !== 'boolean') throw new Error('Steam не подтвердил параметры установки')
  return plan as InstallPlan
}
export async function confirmInstall(plan: InstallPlan): Promise<'requested' | 'steam_required'> {
  if (plan.status !== 'ready' || !plan.can_install) throw new InstallRequestError('Дождитесь подготовки Steam')
  const result = await installRequest(plan.appid, 'confirm', { ticket:plan.ticket, folder:plan.folder })
  if (!['requested', 'steam_required'].includes(result.status)) throw new Error('Steam не начал установку')
  return result.status
}
export async function cancelInstall(plan: InstallPlan) {
  return installRequest(plan.appid, 'cancel', { ticket:plan.ticket })
}
export async function controlDownload(appid:number, action:'pause'|'resume'|'cancel', plan?:InstallPlan):Promise<{status:string}> {
  const result=await installRequest(appid,action,plan ? {ticket:plan.ticket} : {})
  if(!['paused','downloading','cancelled','stopped','pending','cancelling'].includes(result.status)) throw new InstallRequestError('Steam не подтвердил действие')
  return result
}

export async function getGames(): Promise<LibraryCatalog> {
  const response = await fetch('/api/library', { cache: 'no-store', signal: AbortSignal.timeout(12_000) })
  if (!response.ok) throw new Error('Не удалось прочитать библиотеку Steam')
  const data = await response.json()
  if (typeof data?.owned_available !== 'boolean' || !Array.isArray(data.games) || !data.games.every((game: InstalledGame) =>
    game && Number.isInteger(game.appid) && game.appid > 0 && game.appid <= 4_294_967_295 &&
    typeof game.name === 'string' && game.name.trim() && typeof game.installed === 'boolean',
  )) throw new Error('Сервис вернул некорректную библиотеку')
  return data as LibraryCatalog
}

export async function installGame(appid: number): Promise<void> {
  const response = await fetch(`/api/games/${appid}/install`, { method:'POST', headers:{'Content-Type':'application/json'}, body:'{}', signal:AbortSignal.timeout(12_000) })
  const data = await response.json().catch(() => null)
  if (!response.ok || data?.appid !== appid || data?.status !== 'requested') throw new Error(data?.error || 'Steam не принял запрос установки')
}

export interface GameRun {appid:number; attempt:number; state:'unknown'|'starting'|'running'|'exited'|'failed'}
export async function gameState(appid:number):Promise<GameRun> {
  const response=await fetch(`/api/games/${appid}/state`,{cache:'no-store',signal:AbortSignal.timeout(6000)})
  const data=await response.json()
  if(!response.ok || data?.appid!==appid || !Number.isSafeInteger(data.attempt) || !['unknown','starting','running','exited','failed'].includes(data.state)) throw new Error('Состояние игры недоступно')
  return data as GameRun
}
const pendingLaunches = new Map<number, Promise<number>>()
export function launchGame(appid: number): Promise<number> {
  const pending = pendingLaunches.get(appid)
  if (pending) return pending
  const request = launchOrResume(appid).finally(() => pendingLaunches.delete(appid))
  pendingLaunches.set(appid, request)
  return request
}
async function launchOrResume(appid: number): Promise<number> {
  // Reloads/reopened cards must adopt the real active AppID, not launch again.
  const current = await gameState(appid)
  if (current.attempt > 0 && ['starting', 'running'].includes(current.state)) return current.attempt
  try {
    return await requestLaunch(appid)
  } catch (error) {
    // A lost response cannot establish that the accepted launch failed.
    const state = await gameState(appid).catch(() => null)
    if (state && state.attempt > 0 && ['starting', 'running'].includes(state.state)) return state.attempt
    throw error
  }
}
async function requestLaunch(appid: number): Promise<number> {
  const response = await fetch(`/api/games/${appid}/launch`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: '{}',
    signal: AbortSignal.timeout(75_000),
  })
  if (!response.ok) {
    const data = await response.json().catch(() => null)
    throw new Error(typeof data?.error === 'string' ? data.error : 'Не удалось обратиться к Steam')
  }
  const data = await response.json().catch(() => null)
  if (response.status !== 202 || data?.appid !== appid || data?.status !== 'starting' || !Number.isSafeInteger(data?.attempt) || data.attempt<=0) {
    throw new Error('Steam не подтвердил запуск игры. Проверьте окно Steam.')
  }
  return data.attempt
}
