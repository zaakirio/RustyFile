import { useState, useEffect } from 'react'
import { api } from '../api/client'
import type { SearchParams, SearchResponse } from '../lib/types'

export function useSearch({ q, type, scope, path, offset }: SearchParams, version: number) {
  const [page, setPage] = useState<{ key: string; data?: SearchResponse; error?: string }>()
  const key = JSON.stringify([q, type, scope, path, offset])

  useEffect(() => {
    if (q.length < 2) return
    const controller = new AbortController()
    const { signal } = controller
    const timer = setTimeout(async () => {
      try {
        const data = await api.search({ q, type, scope, path, offset, limit: 50 }, signal)
        if (!signal.aborted) setPage({ key, data })
      } catch (err) {
        if (!signal.aborted) setPage({ key, error: err instanceof Error ? err.message : 'Search failed' })
      }
    }, 300)

    return () => {
      clearTimeout(timer)
      controller.abort()
    }
  }, [key, q, type, scope, path, offset, version])

  return page?.key === key ? page : undefined
}
