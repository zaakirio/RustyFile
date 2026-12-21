import { memo, createElement } from 'react'
import { Link } from 'react-router'
import { Trash, Download, EditPencil, Expand, ShareAndroid } from 'iconoir-react'
import type { FileEntry } from '../lib/types'
import { formatSize, formatDate } from '../lib/format'
import { getFileIcon } from '../lib/icons'
import { encodeFsPath, isTextFile } from '../lib/paths'
import { isExtractableArchive, directoryZipUrl } from '../lib/archive'

interface FileRowProps {
  entry: FileEntry
  onDelete: (path: string) => void
  isSelected: boolean
  onToggleSelect: (path: string) => void
  showFullPath: boolean
  onExtract: (path: string) => void
  onShare: (entry: FileEntry) => void
}

function openRoute(entry: FileEntry) {
  if (entry.is_dir) return 'browse'
  if (isTextFile(entry)) return 'edit'
  if (entry.mime_type?.startsWith('video/') || entry.mime_type?.startsWith('audio/')) return 'play'
  if (entry.mime_type?.startsWith('image/')) return 'preview'
}

const action = 'p-2 md:p-1.5 text-muted hover:text-primary focus-visible:text-primary'

export default memo(function FileRow({
  entry, onDelete, isSelected, onToggleSelect, showFullPath, onExtract, onShare,
}: FileRowProps) {
  const path = encodeFsPath(entry.path)
  const label = showFullPath ? entry.path : entry.name
  const route = openRoute(entry)
  const download = entry.is_dir ? directoryZipUrl(entry.path) : `/api/fs/download/${path}`
  const name = (
    <>
      {createElement(getFileIcon(entry), {
        width: 18, height: 18, strokeWidth: 1.8,
        className: `shrink-0 ${entry.is_dir ? 'text-primary' : 'text-muted'}`,
      })}
      <span className="min-w-0">
        <span className={`block truncate text-[14px] ${entry.is_dir ? 'font-bold' : ''}`}>{label}</span>
        <span className="block truncate md:hidden text-[11px] text-muted">
          {entry.is_dir ? 'DIR' : formatSize(entry.size)} · {formatDate(entry.modified)}
        </span>
      </span>
    </>
  )
  const linkStyle = 'flex items-center gap-2 min-w-0 flex-1 self-stretch hover:text-primary'
  return (
    <div className={`grid grid-cols-[minmax(0,1fr)_auto] md:grid-cols-[minmax(0,1fr)_100px_140px_140px] items-center min-h-14 md:min-h-11 px-2 md:px-4 group ${isSelected ? 'bg-primary/10' : 'hover:bg-surface'}`}>
      <div className="flex items-center min-w-0 self-stretch">
        <label className="flex items-center justify-center cursor-pointer pr-2 md:pr-3 self-stretch">
          <input
            type="checkbox"
            aria-label={`Select ${label}`}
            checked={isSelected}
            onChange={() => onToggleSelect(entry.path)}
            className="w-4 h-4 accent-[var(--color-primary)] cursor-pointer"
          />
        </label>
        {route ? (
          <Link className={linkStyle} title={label} aria-label={label} to={`/${route}/${path}`}>{name}</Link>
        ) : (
          <a className={linkStyle} title={label} aria-label={label} href={download}>{name}</a>
        )}
      </div>
      <span className="hidden md:block font-mono text-[12px] text-muted">
        {entry.is_dir ? '--' : formatSize(entry.size)}
      </span>
      <span className="hidden md:block font-mono text-[12px] text-muted" title={entry.modified}>
        {formatDate(entry.modified)}
      </span>
      <div className="flex items-center justify-end md:gap-1">
        {route === 'edit' && (
          <Link to={`/edit/${path}`} className={`hidden md:block ${action}`} title="Edit" aria-label={`Edit ${label}`}>
            <EditPencil width={16} height={16} strokeWidth={2} />
          </Link>
        )}
        {isExtractableArchive(entry) && (
          <button onClick={() => onExtract(entry.path)} className={action} title="Extract here" aria-label={`Extract ${label}`}>
            <Expand width={16} height={16} strokeWidth={2} />
          </button>
        )}
        <button onClick={() => onShare(entry)} className={action} title="Share" aria-label={`Share ${label}`}>
          <ShareAndroid width={16} height={16} strokeWidth={2} />
        </button>
        <a href={download} className={action} title={entry.is_dir ? 'Download as ZIP' : 'Download'}
          aria-label={entry.is_dir ? `Download ${label} as ZIP` : `Download ${label}`}>
          <Download width={16} height={16} strokeWidth={2} />
        </a>
        <button onClick={() => onDelete(entry.path)} className={action} title="Delete" aria-label={`Delete ${label}`}>
          <Trash width={16} height={16} strokeWidth={2} />
        </button>
      </div>
    </div>
  )
})
