import { useState, useEffect, useCallback } from 'react'
import { useLocation, useNavigate, useBlocker } from 'react-router'
import { NavArrowLeft, NavArrowRight } from 'iconoir-react'
import { useAuth } from '../hooks/auth-context'
import { api } from '../api/client'
import { encodeFsPath, extractFsPath } from '../lib/paths'
import { languageLabel } from '../lib/editorLanguage'
import Breadcrumbs from '../components/Breadcrumbs'
import CodeEditor from '../components/CodeEditor'
import type { FileInfo } from '../lib/types'

export default function EditorPage() {
  const location = useLocation()
  const navigate = useNavigate()

  // Extract file path from URL: /edit/path/to/file.txt -> "path/to/file.txt"
  const filePath = extractFsPath(location.pathname, '/edit/')

  const filename = filePath.split('/').pop() ?? ''
  const language = languageLabel(filename)

  const { user, draft, setDraft } = useAuth()
  const [restored] = useState(() =>
    draft && draft.userId === user?.id && draft.pathname === location.pathname ? draft : null,
  )
  const [originalContent, setOriginalContent] = useState(restored?.originalContent ?? '')
  const [content, setContent] = useState(restored?.content ?? '')
  const [loading, setLoading] = useState(!restored)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [cursorPos, setCursorPos] = useState({ line: 1, col: 1 })

  const [revision, setRevision] = useState(restored?.revision)
  const modified = content !== originalContent
  const blocker = useBlocker(modified)
  useEffect(() => {
    if (blocker.state !== 'blocked') return
    if (window.confirm('You have unsaved changes. Discard them?')) blocker.proceed()
    else blocker.reset()
  }, [blocker])

  // Capture before the auth gate unmounts the editor. Keep the original revision for If-Match.
  useEffect(() => {
    if (!modified || !revision || !user) return
    const capture = () => setDraft({ userId: user.id, pathname: location.pathname, originalContent, content, revision })
    window.addEventListener('rustyfile:auth-expired', capture, true)
    return () => window.removeEventListener('rustyfile:auth-expired', capture, true)
  }, [modified, revision, user, location.pathname, originalContent, content, setDraft])

  // Warn on browser navigation when modified
  useEffect(() => {
    if (!modified) return
    const handler = (e: BeforeUnloadEvent) => {
      e.preventDefault()
      e.returnValue = ' '
    }
    window.addEventListener('beforeunload', handler)
    return () => window.removeEventListener('beforeunload', handler)
  }, [modified])

  // Load file content on mount
  useEffect(() => {
    if (restored) {
      setDraft(null)
      return
    }
    let cancelled = false
    const load = async () => {
      setLoading(true)
      setError(null)
      try {
        const info = await api.get<FileInfo>(`/api/entries/${encodeFsPath(filePath)}?content=true`)
        if (!cancelled) {
          if (info.content === undefined || !info.revision) throw new Error('Cannot open this file as text')
          const text = info.content
          setRevision(info.revision)
          setOriginalContent(text)
          setContent(text)
        }
      } catch (err) {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : 'Failed to load file')
        }
      } finally {
        if (!cancelled) setLoading(false)
      }
    }
    load()
    return () => { cancelled = true }
  }, [filePath, restored, setDraft])

  // Save handler
  const handleSave = useCallback(async () => {
    if (saving || loading || !modified || !revision) return
    setError(null)
    setSaving(true)
    try {
      const saved = await api.put<{ revision: string }>(`/api/entries/${encodeFsPath(filePath)}`, content, revision)
      setRevision(saved.revision)
      setOriginalContent(content)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to save file')
    } finally {
      setSaving(false)
    }
  }, [filePath, content, saving, loading, modified, revision])

  // Close handler - navigate to parent directory
  const handleClose = useCallback(() => {
    const parts = filePath.split('/')
    parts.pop()
    const parentDir = encodeFsPath(parts.join('/'))
    navigate(`/browse/${parentDir}`)
  }, [filePath, navigate])

  // Keyboard shortcut: Ctrl/Cmd+S to save
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === 's') {
        e.preventDefault()
        handleSave()
      }
    }
    window.addEventListener('keydown', handler)
    return () => window.removeEventListener('keydown', handler)
  }, [handleSave])

  if (loading) {
    return (
      <div className="flex-1 flex items-center justify-center font-mono text-primary text-lg tracking-widest uppercase">
        [ LOADING... ]
      </div>
    )
  }

  if (error && !content && !originalContent) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center gap-4">
        <p className="font-mono text-primary text-sm uppercase tracking-widest">
          [ ERROR ]
        </p>
        <p className="font-mono text-muted text-xs">{error}</p>
        <button
          onClick={handleClose}
          className="font-mono text-[13px] font-bold uppercase tracking-widest px-3 py-1.5 bg-transparent border border-borders text-text-main hover:border-text-main hover:-translate-x-0.5 hover:-translate-y-0.5 hover:shadow-[4px_4px_0px_#F2F2F2] transition-all"
        >
          CLOSE
        </button>
      </div>
    )
  }

  return (
    <div className="flex-1 flex flex-col overflow-hidden">
      {/* Navigation header */}
      <header className="h-14 border-b border-borders flex items-center px-4 md:px-6 shrink-0 gap-4">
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
          path={filePath}
          onNavigate={(p) => navigate(`/browse/${encodeFsPath(p)}`)}
        />
        <div className="ml-auto flex items-center gap-2 shrink-0">
          <span className="font-mono text-[11px] text-muted uppercase tracking-wider hidden md:block">
            {modified ? 'MODIFIED' : ''}
          </span>
          {error && (
            <span className="font-mono text-[11px] text-primary uppercase tracking-wider mr-2">
              {error}
            </span>
          )}
          <button
            onClick={handleSave}
            disabled={!revision || saving || !modified}
            className="font-mono text-[13px] font-bold uppercase tracking-widest px-3 py-1.5 bg-primary text-background hover:-translate-x-0.5 hover:-translate-y-0.5 hover:shadow-[4px_4px_0px_#E45301] transition-all disabled:opacity-40 disabled:hover:translate-x-0 disabled:hover:translate-y-0 disabled:hover:shadow-none"
          >
            {saving ? 'SAVING...' : 'SAVE'}
          </button>
          <button
            onClick={handleClose}
            className="font-mono text-[13px] font-bold uppercase tracking-widest px-3 py-1.5 bg-transparent border border-borders text-text-main hover:border-text-main transition-colors"
          >
            CLOSE
          </button>
        </div>
      </header>

      {/* Editor area */}
      <div className="flex-1 flex flex-col overflow-hidden">
        <CodeEditor
          filename={filename}
          value={content}
          onChange={setContent}
          onCursorChange={setCursorPos}
        />
      </div>

      {/* Status bar */}
      <footer className="h-6 bg-surface border-t border-borders flex items-center px-4 shrink-0">
        <div className="flex items-center gap-4">
          <span className="font-mono text-[11px] text-muted uppercase tracking-wider">
            UTF-8
          </span>
          <span className="font-mono text-[11px] text-muted uppercase tracking-wider">
            {language}
          </span>
        </div>
        <div className="ml-auto">
          <span className="font-mono text-[11px] text-muted uppercase tracking-wider">
            Ln {cursorPos.line}, Col {cursorPos.col}
          </span>
        </div>
      </footer>
    </div>
  )
}
