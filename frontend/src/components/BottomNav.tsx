import { NavLink, useLocation } from 'react-router'
import { Folder, EditPencil, MediaVideo, ShareAndroid } from 'iconoir-react'

const TABS = [
  { to: '/browse', label: 'BROWSE', icon: Folder, needsFile: false },
  { to: '/edit', label: 'EDITOR', icon: EditPencil, needsFile: true },
  { to: '/play', label: 'MEDIA', icon: MediaVideo, needsFile: true },
  { to: '/shares', label: 'SHARES', icon: ShareAndroid, needsFile: false },
] as const

export default function BottomNav() {
  const location = useLocation()

  return (
    <nav className="md:hidden fixed bottom-0 left-0 right-0 h-20 bg-surface-lowest flex items-stretch z-50">
      {TABS.map(({ to, label, icon: Icon, needsFile }) => {
        const activeFile = location.pathname.startsWith(to + '/')
        if (needsFile && !activeFile) {
          return (
            <span key={to} aria-disabled="true" className="flex-1 flex flex-col items-center justify-center gap-1.5 text-muted/60">
              <Icon width={20} height={20} strokeWidth={1.8} />
              <span className="font-mono text-[10px] tracking-widest">{label}</span>
            </span>
          )
        }
        const dest = needsFile ? location.pathname : to
        return (
          <NavLink
            key={to}
            to={dest}
            onClick={e => { if (location.pathname === dest) e.preventDefault() }}
            className={({ isActive }) =>
              `flex-1 flex flex-col items-center justify-center gap-1.5 transition-colors ${
                isActive
                  ? 'text-primary-light border-t-[4px] border-primary-light'
                  : 'text-muted hover:text-primary'
              }`
            }
          >
            <Icon width={20} height={20} strokeWidth={1.8} />
            <span className="font-mono text-[10px] uppercase tracking-widest">
              {label}
            </span>
          </NavLink>
        )
      })}
    </nav>
  )
}
