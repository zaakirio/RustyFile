import { useState, useCallback, useEffect, useRef } from 'react'
import { useLocation, useNavigate } from 'react-router'
import { Upload, FolderPlus, Refresh, Xmark, Check, NavArrowLeft, NavArrowRight, Search as SearchIcon } from 'iconoir-react'
import { api } from '../api/client'
import { useFiles } from '../hooks/useFiles'
import { useFileEvents } from '../hooks/useFileEvents'
import { useTusUpload } from '../hooks/useTusUpload'
import { useDragDrop } from '../hooks/useDragDrop'
import { extractFsPath, encodeFsPath } from '../lib/paths'
import type { SearchParams, SearchScope } from '../lib/types'
import { useSearch } from '../hooks/useSearch'
import Breadcrumbs from '../components/Breadcrumbs'
import FileList from '../components/FileList'
import DropZone from '../components/DropZone'
import UploadFAB from '../components/UploadFAB'
import UploadManager from '../components/UploadManager'

export default function BrowserPage() {
  const location = useLocation()
  const currentPath = extractFsPath(location.pathname, '/browse/')
  const [version, setVersion] = useState(0)
  const refresh = useCallback(() => setVersion(v => v + 1), [])
  useFileEvents(currentPath, refresh)

  // Keep the upload queue alive across navigation. Reset directory state and selection.
  const { items, addFiles, pauseUpload, resumeUpload, clearCompleted } =
    useTusUpload({ currentPath, onAllComplete: refresh })
  const { isDragging, dragHandlers, uploadFromPicker } = useDragDrop(addFiles)

  return (
    <div className="relative flex-1 flex flex-col overflow-hidden" {...dragHandlers}>
      <DropZone visible={isDragging} targetPath={currentPath} />
      <UploadManager items={items} onPause={pauseUpload} onResume={resumeUpload} onClear={clearCompleted} />
      <Directory
        key={currentPath}
        currentPath={currentPath}
        version={version}
        refresh={refresh}
        uploadFromPicker={uploadFromPicker}
      />
      <UploadFAB onClick={uploadFromPicker} />
    </div>
  )
}

interface DirectoryProps {
  currentPath: string
  version: number
  refresh: () => void
  uploadFromPicker: () => void
}

function Directory({ currentPath, version, refresh, uploadFromPicker }: DirectoryProps) {
  const navigate = useNavigate()
  const [actionError, setActionError] = useState<string | null>(null)
  const [actionNotice, setActionNotice] = useState<string | null>(null)
  const [extracting, setExtracting] = useState<string | null>(null)
  const [showNewFolder, setShowNewFolder] = useState(false)
  const [newFolderName, setNewFolderName] = useState('')
  const [sort, setSort] = useState('name:asc')
  const [searchMode, setSearchMode] = useState(false)
  const [q, setQuery] = useState('')
  const [type, setType] = useState<SearchParams['type']>()
  const [scope, setScope] = useState<SearchScope>('names')
  const searchInput = useRef<HTMLInputElement>(null)
  // The server can cap the page size below our request.
  const [offsets, setOffsets] = useState<number[]>([])
  const offset = offsets.at(-1) ?? 0
  const searching = q.length >= 2
  const page = useFiles(searching ? null : currentPath, offset, sort, version)
  const search = useSearch({ q, type, scope, path: currentPath || undefined, offset }, version)
  const items = searching ? search?.data?.results : page?.listing?.items
  const total = (searching ? search?.data?.total : page?.listing?.total) ?? items?.length ?? 0
  const error = searching ? search?.error : page?.error

  const openSearch = useCallback(() => {
    setShowNewFolder(false)
    setSearchMode(true)
    searchInput.current?.focus()
  }, [])

  const closeSearch = useCallback(() => {
    setSearchMode(false)
    setQuery('')
    setType(undefined)
    setScope('names')
    setOffsets([])
  }, [])

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (document.querySelector('dialog[open]')) return
      if ((e.ctrlKey || e.metaKey) && e.key === 'f') {
        e.preventDefault()
        openSearch()
      } else if (e.key === 'Escape' && searchMode) {
        closeSearch()
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [openSearch, closeSearch, searchMode])

  const handleExtract = useCallback(async (path: string) => {
    if (extracting) return
    setActionError(null)
    setActionNotice(null)
    setExtracting(path)
    try {
      const res = await api.post<{ message: string }>('/api/archive/extract', { path })
      setActionNotice(res.message)
      refresh()
    } catch (err) {
      setActionError(err instanceof Error ? err.message : 'Extraction failed')
    } finally {
      setExtracting(null)
    }
  }, [refresh, extracting])

  const cancelNewFolder = useCallback(() => {
    setShowNewFolder(false)
    setNewFolderName('')
  }, [])

  const handleCreateDir = async () => {
    const name = newFolderName.trim()
    if (!name) return
    if (name === '.' || name === '..' || /[\\/]/.test(name)) {
      setActionError('Enter one folder name without path separators.')
      return
    }
    setActionError(null)
    try {
      const dirPath = currentPath ? `${currentPath}/${name}` : name
      await api.post(`/api/entries/${encodeFsPath(dirPath)}`, { type: 'directory' })
      cancelNewFolder()
      refresh()
    } catch (err) {
      setActionError(err instanceof Error ? err.message : 'Failed to create folder')
    }
  }

  return (
    <>
      {/* Action error banner */}
      {actionError && (
        <div className="bg-surface border-b border-borders px-4 py-2.5 flex items-center gap-3">
          <span className="font-mono text-[12px] text-primary uppercase tracking-widest font-bold flex-1">
            [ ERROR: {actionError} ]
          </span>
          <button
            onClick={() => setActionError(null)}
            className="p-1 text-muted hover:text-primary transition-colors shrink-0"
            title="Dismiss"
          >
            <Xmark width={16} height={16} strokeWidth={2} />
          </button>
        </div>
      )}

      {/* Action notice banner (success / progress) */}
      {(actionNotice || extracting) && (
        <div className="bg-surface border-b border-borders px-4 py-2.5 flex items-center gap-3">
          <span className="font-mono text-[12px] text-text-main uppercase tracking-widest font-bold flex-1">
            [ {extracting ? `EXTRACTING ${extracting.split('/').pop()}...` : actionNotice} ]
          </span>
          {!extracting && (
            <button
              onClick={() => setActionNotice(null)}
              className="p-1 text-muted hover:text-primary transition-colors shrink-0"
              title="Dismiss"
            >
              <Xmark width={16} height={16} strokeWidth={2} />
            </button>
          )}
        </div>
      )}

      {/* Header with breadcrumbs + action buttons */}
      <header className="min-h-14 border-b border-borders flex items-center px-2 md:px-4 shrink-0 gap-1 md:gap-3">
        {searchMode ? (
          <div className="flex-1 flex items-center gap-2 min-w-0">
            <SearchIcon width={16} height={16} strokeWidth={1.8} className="text-muted shrink-0" />
            <input
              type="text"
              ref={searchInput}
              aria-label="Search files"
              value={q}
              onChange={(e) => { setOffsets([]); setQuery(e.target.value) }}
              className="flex-1 min-w-0 h-8 bg-background border border-borders text-text-main font-mono text-[13px] px-3 rounded-none focus:border-primary focus:outline-none transition-colors"
              placeholder="Search files..."
              autoFocus
            />
            <select
              aria-label="Search scope"
              value={scope}
              onChange={(e) => { setOffsets([]); setScope(e.target.value as SearchScope) }}
              className="h-8 bg-background border border-borders text-text-main font-mono text-[11px] px-1"
            >
              <option value="names">NAMES</option>
              <option value="content">CONTENTS</option>
              <option value="both">BOTH</option>
            </select>
            <select
              aria-label="File type"
              value={type || ''}
              onChange={(e) => { setOffsets([]); setType((e.target.value || undefined) as SearchParams['type']) }}
              className="h-8 bg-background border border-borders text-text-main font-mono text-[11px] px-2 rounded-none focus:border-primary focus:outline-none uppercase tracking-widest"
            >
              <option value="">ALL</option>
              <option value="file">FILES</option>
              <option value="dir">FOLDERS</option>
              <option value="image">IMAGES</option>
              <option value="video">VIDEO</option>
              <option value="audio">AUDIO</option>
              <option value="document">DOCS</option>
            </select>
            <button onClick={closeSearch} className="p-1.5 text-muted hover:text-primary transition-colors" title="Close search">
              <Xmark width={16} height={16} strokeWidth={2} />
            </button>
          </div>
        ) : (
          <>
            <div className="flex items-center gap-1 shrink-0">
              <button
                onClick={() => navigate(-1)}
                className="p-1.5 text-muted hover:text-primary transition-colors"
                title="Back"
              >
                <NavArrowLeft width={18} height={18} strokeWidth={1.8} />
              </button>
              <button
                onClick={() => navigate(1)}
                className="p-1.5 text-muted hover:text-primary transition-colors"
                title="Forward"
              >
                <NavArrowRight width={18} height={18} strokeWidth={1.8} />
              </button>
            </div>
            <Breadcrumbs
              path={currentPath}
              onNavigate={(p) => navigate(`/browse/${encodeFsPath(p)}`)}
            />

            <div className="ml-auto flex items-center md:gap-1 shrink-0">
              <select
                aria-label="Sort files"
                value={sort}
                onChange={e => { setOffsets([]); setSort(e.target.value) }}
                className="w-16 md:w-24 h-8 bg-background border border-borders text-text-main font-mono text-[11px] px-1"
              >
                <option value="name:asc">NAME ↑</option>
                <option value="name:desc">NAME ↓</option>
                <option value="size:asc">SIZE ↑</option>
                <option value="size:desc">SIZE ↓</option>
                <option value="modified:asc">DATE ↑</option>
                <option value="modified:desc">DATE ↓</option>
                <option value="type:asc">TYPE ↑</option>
                <option value="type:desc">TYPE ↓</option>
              </select>
              <button onClick={openSearch} className="p-2 text-muted hover:text-primary transition-colors" title="Search (Ctrl+F)">
                <SearchIcon width={18} height={18} strokeWidth={1.8} />
              </button>
              <button
                onClick={() => refresh()}
                className="p-2 text-muted hover:text-primary transition-colors"
                title="Refresh"
              >
                <Refresh width={18} height={18} strokeWidth={1.8} />
              </button>
              <button
                onClick={() => setShowNewFolder(true)}
                className="flex p-2 text-muted hover:text-primary transition-colors"
                title="New folder"
              >
                <FolderPlus width={18} height={18} strokeWidth={1.8} />
              </button>
              <button
                onClick={uploadFromPicker}
                className="hidden md:flex items-center gap-2 h-9 px-4 bg-primary text-background font-mono text-[12px] font-bold uppercase tracking-widest hover:-translate-x-0.5 hover:-translate-y-0.5 hover:shadow-[3px_3px_0px_#F2F2F2] transition-all"
              >
                <Upload width={14} height={14} strokeWidth={2} />
                UPLOAD
              </button>
            </div>
          </>
        )}
      </header>

      {/* Inline new folder input */}
      {showNewFolder && (
        <div className="border-b border-borders px-4 md:px-6 py-2 flex items-center gap-2 bg-surface">
          <span className="font-mono text-[12px] text-muted uppercase tracking-widest shrink-0">
            NAME:
          </span>
          <input
            type="text"
            value={newFolderName}
            onChange={(e) => setNewFolderName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') handleCreateDir()
              if (e.key === 'Escape') cancelNewFolder()
            }}
            className="flex-1 min-w-0 h-8 bg-background border border-borders text-text-main font-mono text-[13px] px-3 rounded-none focus:border-primary focus:outline-none transition-colors"
            placeholder="folder-name"
            autoFocus
          />
          <button
            onClick={handleCreateDir}
            className="p-1.5 text-muted hover:text-primary transition-colors"
            title="Create"
          >
            <Check width={16} height={16} strokeWidth={2} />
          </button>
          <button
            onClick={cancelNewFolder}
            className="p-1.5 text-muted hover:text-primary transition-colors"
            title="Cancel"
          >
            <Xmark width={16} height={16} strokeWidth={2} />
          </button>
        </div>
      )}

      {error || !items ? (
        <div role="status" className="flex-1 flex items-center justify-center font-mono text-sm text-muted">
          [ {error ? `ERROR: ${error}` : searching ? 'SEARCHING...' : 'LOADING...'} ]
        </div>
      ) : (
        <FileList
          key={JSON.stringify([searchMode, q, type, scope, offset, sort])}
          items={items}
          total={total}
          offset={offset}
          onNext={() => setOffsets([...offsets, offset + items.length])}
          onPrevious={() => setOffsets(offsets.slice(0, -1))}
          searching={searching}
          onExtract={handleExtract}
          onRefresh={refresh}
          onError={setActionError}
        />
      )}
    </>
  )
}
