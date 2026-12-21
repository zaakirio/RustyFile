import { createContext, useContext } from 'react'
import type { User } from '../lib/types'

interface EditorDraft {
  userId: number
  pathname: string
  originalContent: string
  content: string
  revision: string
}

export interface AuthState {
  draft: EditorDraft | null
  setDraft: (draft: EditorDraft | null) => void
  user: User | null
  loading: boolean
  setupRequired: boolean | null
  login: (username: string, password: string) => Promise<void>
  setupAdmin: (username: string, password: string) => Promise<void>
  logout: () => void
}

export const AuthContext = createContext<AuthState | null>(null)

export function useAuth() {
  const ctx = useContext(AuthContext)
  if (!ctx) throw new Error('useAuth must be used within AuthProvider')
  return ctx
}
