import { useEffect, useRef } from 'react'

/** Mirror of the backend's serde-tagged FsEvent enum. */
interface FsEvent {
  type: 'dir_changed'
  /** Root-relative directory path; empty string for the root itself. */
  path: string
}

/** Coalesce bursts of change events into a single refresh. */
const REFRESH_DEBOUNCE_MS = 300

// A sidebar and file list share the limited HTTP/1.1 connections for this origin.
let source: EventSource | undefined
const listeners = new Set<(path: string) => void>()

function subscribe(listener: (path: string) => void) {
  listeners.add(listener)
  if (!source) {
    source = new EventSource('/api/events')
    source.onmessage = (e: MessageEvent<string>) => {
      let event: FsEvent
      try {
        event = JSON.parse(e.data) as FsEvent
      } catch {
        return
      }
      if (event.type === 'dir_changed') {
        listeners.forEach(notify => notify(event.path))
      }
    }
  }
  return () => {
    listeners.delete(listener)
    if (!listeners.size) {
      source?.close()
      source = undefined
    }
  }
}

export function useFileEvents(currentPath: string, onDirChanged: () => void) {
  const pathRef = useRef(currentPath)
  const onDirChangedRef = useRef(onDirChanged)

  useEffect(() => {
    pathRef.current = currentPath
    onDirChangedRef.current = onDirChanged
  }, [currentPath, onDirChanged])

  useEffect(() => {
    let debounceTimer: number | undefined
    const unsubscribe = subscribe(path => {
      if (path !== pathRef.current) return
      window.clearTimeout(debounceTimer)
      debounceTimer = window.setTimeout(() => onDirChangedRef.current(), REFRESH_DEBOUNCE_MS)
    })
    return () => {
      window.clearTimeout(debounceTimer)
      unsubscribe()
    }
  }, [])
}
