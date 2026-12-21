import { memo, useCallback, useLayoutEffect, useRef, useState } from 'react'
import { api } from '../api/client'
import { downloadSelectionAsZip } from '../lib/archive'
import { encodeFsPath } from '../lib/paths'
import type { SearchHit } from '../lib/types'
import FileRow from './FileRow'
import SearchSnippet from './SearchSnippet'
import ShareDialog from './ShareDialog'

interface FileListProps {
  items: SearchHit[]
  searching: boolean
  offset: number
  total: number
  onNext: () => void
  onPrevious: () => void
  onExtract: (path: string) => void
  onRefresh: () => void
  onError: (message: string | null) => void
}

const button = 'min-h-8 px-2 border border-borders hover:border-primary focus-visible:border-primary'

function ConfirmDelete({ paths, onCancel, onConfirm }: {
  paths: string[]
  onCancel: () => void
  onConfirm: () => void
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  return (
    <dialog
      ref={ref}
      onCancel={onCancel}
      aria-labelledby="delete-title"
      className="m-auto w-[min(90%,420px)] bg-surface border border-borders text-text-main backdrop:bg-background/80 p-5"
    >
      <h2 id="delete-title" className="font-bold uppercase tracking-wider mb-3">
        DELETE {paths.length === 1 ? paths[0] : `${paths.length} ITEMS`}?
      </h2>
      {paths.length > 1 && (
        <ul className="max-h-60 overflow-y-auto font-mono text-sm break-all">
          {paths.map(path => <li key={path}>{path}</li>)}
        </ul>
      )}
      <p className="my-4 text-sm">This permanently deletes the selected items and all folder contents.</p>
      <div className="flex justify-end gap-3">
        <button className={button} onClick={onCancel}>NO</button>
        <button className={`${button} bg-primary text-background`} onClick={onConfirm}>YES</button>
      </div>
    </dialog>
  )
}

export default memo(function FileList({
  items, searching, offset, total, onNext, onPrevious, onExtract, onRefresh, onError,
}: FileListProps) {
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const [pending, setPending] = useState<string[]>([])
  const [deleting, setDeleting] = useState(false)
  const [shareEntry, setShareEntry] = useState<SearchHit | null>(null)
  const visible = items.map(entry => entry.path)
  // Live updates can remove or move entries while a selection is open.
  const targets = visible.filter(path => selected.has(path))
  const toggle = useCallback((path: string) => {
    setSelected(prev => {
      const next = new Set(prev)
      if (next.has(path)) next.delete(path)
      else next.add(path)
      return next
    })
  }, [])
  const requestDelete = useCallback((path: string) => setPending([path]), [])

  async function confirmDelete() {
    setPending([])
    if (!pending.every(path => visible.includes(path))) {
      onError('Folder contents changed. Check the selection and try again.')
      return
    }
    onError(null)
    setDeleting(true)
    const results = await Promise.allSettled(
      pending.map(path => api.delete(`/api/entries/${encodeFsPath(path)}`)),
    )
    const failed = results.filter(result => result.status === 'rejected')
    if (failed.length) onError(`${failed.length} of ${pending.length} failed to delete. ${failed[0].reason}`)
    setSelected(new Set())
    setDeleting(false)
    onRefresh()
  }

  const paginated = total > items.length || offset > 0
  const dirs = items.filter(item => item.is_dir).length
  const files = items.length - dirs

  return (
    <>
      {shareEntry && (
        <ShareDialog key={shareEntry.path} entry={shareEntry} onClose={() => setShareEntry(null)} />
      )}
      {pending.length > 0 && (
        <ConfirmDelete paths={pending} onCancel={() => setPending([])} onConfirm={confirmDelete} />
      )}
      {targets.length > 0 && (
        <div className="flex items-center flex-wrap gap-2 px-3 py-2 bg-surface border-b border-borders font-mono text-xs font-bold">
          <span>{targets.length} SELECTED</span>
          <button className={button} onClick={() => setSelected(new Set(visible))}>
            {paginated ? 'ALL ON PAGE' : 'ALL'}
          </button>
          <button className={button} onClick={() => setSelected(new Set())}>NONE</button>
          <button className={`ml-auto ${button}`} onClick={() => downloadSelectionAsZip(targets)}>DOWNLOAD ZIP</button>
          <button className={`${button} bg-primary text-background`} disabled={deleting} onClick={() => setPending(targets)}>
            {deleting ? 'DELETING...' : 'DELETE'}
          </button>
        </div>
      )}
      {paginated && (
        <nav aria-label="Pagination" className="flex items-center justify-between gap-1 px-2 py-1 border-b border-borders font-mono text-[11px]">
          <button className={`${button} disabled:opacity-40`} disabled={!offset} onClick={onPrevious}>PREVIOUS</button>
          <span aria-live="polite">
            {items.length ? `${offset + 1}-${offset + items.length}` : 0} OF {total} {searching ? 'RESULTS' : 'ITEMS'}
          </span>
          <button className={`${button} disabled:opacity-40`} disabled={!items.length || offset + items.length >= total} onClick={onNext}>NEXT</button>
        </nav>
      )}
      {items.length ? (
        <div className="flex-1 overflow-y-auto pb-20 md:pb-0" inert={deleting}>
          <div className="hidden md:grid grid-cols-[minmax(0,1fr)_100px_140px_140px] items-center h-9 px-4 border-b border-borders font-mono text-[11px] text-muted tracking-widest">
            <span>NAME</span><span>SIZE</span><span>MODIFIED</span>
          </div>
          {items.map(entry => (
            <div key={entry.path}>
              <FileRow
                entry={entry}
                onDelete={requestDelete}
                isSelected={selected.has(entry.path)}
                onToggleSelect={toggle}
                onExtract={onExtract}
                onShare={setShareEntry}
                showFullPath={searching}
              />
              {entry.snippet && <SearchSnippet snippet={entry.snippet} />}
            </div>
          ))}
          {!paginated && (
            <div className="flex items-center h-9 px-4 border-t border-borders font-mono text-[11px] text-muted tracking-widest">
              {searching ? `${total} RESULT${total === 1 ? '' : 'S'}`
                : `${dirs} DIR${dirs === 1 ? '' : 'S'} / ${files} FILE${files === 1 ? '' : 'S'}`}
            </div>
          )}
        </div>
      ) : (
        <div className="flex-1 flex items-center justify-center font-mono text-sm text-muted">
          [ {offset ? 'NO ITEMS ON THIS PAGE' : searching ? 'NO RESULTS' : 'EMPTY DIRECTORY'} ]
        </div>
      )}
    </>
  )
})
