import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import ChatView from './ChatView'
import { useT } from '../i18n'
import { errorMessage } from '../lib/errorMessage'

// Bot opens its durable conversation; responsibilities are managed in chat.
export default function MovesView() {
  const t = useT()
  const [conversationId, setConversationId] = useState<string | null>(null)
  const [error, setError] = useState('')
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let live = true
    setError('')
    void invoke<{ conversationId: string }>('ensure_moves_chat').then(agent => {
      if (live) setConversationId(agent.conversationId)
    }).catch(error => { if (live) setError(errorMessage(error)) })
    return () => { live = false }
  }, [attempt])

  if (!conversationId) {
    return (
      <main style={{ padding: 28 }}>
        {error ? (
          <div role="alert">
            {error}{' '}
            <button type="button" onClick={() => setAttempt(value => value + 1)}>
              {t('moves.retry')}
            </button>
          </div>
        ) : (
          <p role="status">{t('moves.loading')}</p>
        )}
      </main>
    )
  }

  return <ChatView key={conversationId} conversationId={conversationId} moves />
}
