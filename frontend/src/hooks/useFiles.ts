import { useState, useEffect } from 'react'
import { api } from '../api/client'
import { encodeFsPath } from '../lib/paths'
import type { DirListing } from '../lib/types'

export function useFiles(path: string | null, offset: number, sort: string, version: number) {
  const [page, setPage] = useState<{ url: string; listing?: DirListing; error?: string }>()
  const [field, order] = sort.split(':')
  const base = path ? `/api/entries/${encodeFsPath(path)}` : '/api/entries'
  const url = path === null ? null : `${base}?limit=100&offset=${offset}&sort=${field}&order=${order}`

  useEffect(() => {
    if (!url) return
    const controller = new AbortController()
    const { signal } = controller
    api.get<DirListing>(url, signal)
      .then((listing) => {
        if (!Array.isArray(listing.items)) throw new Error('This path is not a folder')
        if (!signal.aborted) setPage({ url, listing })
      })
      .catch((err) => {
        if (!signal.aborted) setPage({ url, error: err instanceof Error ? err.message : 'Failed to load' })
      })
    return () => controller.abort()
  }, [url, version])

  return page?.url === url ? page : undefined
}
