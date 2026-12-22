// Decoded image bytes use the browser's HTTP cache; remember working/missing URLs
// across virtual-card mounts so missing artwork doesn't restart a request cascade.
const failures = new Map<string, number>()
const resolved = new Map<string, string>()
const limit = 1024
function remember<T>(cache: Map<string, T>, key: string, value: T) {
  cache.delete(key)
  cache.set(key, value)
  if (cache.size > limit) cache.delete(cache.keys().next().value!)
}
export function coverCandidates(appid?: number, local?: string) {
  const urls = [...new Set([
    local,
    ...(appid ? [
      `https://cdn.akamai.steamstatic.com/steam/apps/${appid}/library_600x900.jpg`,
      `https://cdn.akamai.steamstatic.com/steam/apps/${appid}/library_600x900_2x.jpg`,
      `https://cdn.akamai.steamstatic.com/steam/apps/${appid}/header.jpg`,
    ] : []),
  ].filter((url): url is string => !!url))]
  return candidates(urls)
}
export function heroCandidates(appid: number) {
  return candidates([
    `https://cdn.akamai.steamstatic.com/steam/apps/${appid}/library_hero.jpg`,
    `https://cdn.akamai.steamstatic.com/steam/apps/${appid}/library_hero_2x.jpg`,
  ])
}
function candidates(urls: string[]) {
  const key = urls.join('|')
  const cached = resolved.get(key)
  const available = urls.filter(url => Date.now() - (failures.get(url) ?? 0) > 5 * 60_000)
  if (cached && available.includes(cached)) available.splice(0, 0, ...available.splice(available.indexOf(cached), 1))
  return { key, urls: available }
}
export function coverFailed(url: string) { remember(failures, url, Date.now()) }
export function coverLoaded(key: string, url: string) { failures.delete(url); remember(resolved, key, url) }
