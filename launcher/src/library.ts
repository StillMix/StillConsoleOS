import type { DownloadInfo } from './api'

export type LibraryGame = {
  id: string
  appid: number
  title: string
  subtitle: string
  scene: string
  color: string
  installed: boolean
  owned: boolean
  libraryCached: boolean
  coverUrl?: string
  liveArtwork: boolean
  download?: DownloadInfo
}
