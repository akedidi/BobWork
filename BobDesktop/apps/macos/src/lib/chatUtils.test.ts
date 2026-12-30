import { describe, expect, it } from 'vitest'
import { collapseAssistantRetries, messagesAfterSendFailure, retainTransientSendErrors, sanitizeAssistantContent, type Msg } from './chatUtils'

function message(id: string, role: Msg['role'], state: Msg['state'] = 'done'): Msg {
  return { id, role, state, content: id, ts: `2026-09-24T14:0${id.length}:00Z` }
}

describe('collapseAssistantRetries', () => {
  it('keeps separate proactive results and the delegation acknowledgement in the same user turn', () => {
    const messages = [
      message('user-feedback', 'user'),
      message('review-delegated', 'assistant'),
      message('corrected-code-explanation', 'assistant'),
      message('new-offsite-budget', 'assistant'),
    ]
    expect(collapseAssistantRetries(messages, false, true).map(item => item.id))
      .toEqual(messages.map(item => item.id))
  })

  it('keeps a completed proactive result visible while another owner turn runs', () => {
    const messages = [message('user', 'user'), message('background-result', 'assistant')]
    expect(collapseAssistantRetries(messages, true, true)).toEqual(messages)
  })

  it('renders consecutive attempts for one user turn as one assistant answer', () => {
    const result = collapseAssistantRetries([
      message('user', 'user'),
      message('blocked-attempt', 'assistant', 'error'),
      message('final-attempt', 'assistant'),
    ], false)

    expect(result.map(item => item.id)).toEqual(['user', 'final-attempt'])
  })

  it('hides a stale assistant result while its retry is waiting for first text', () => {
    const result = collapseAssistantRetries([
      message('user', 'user'),
      message('blocked-attempt', 'assistant', 'error'),
    ], true)

    expect(result.map(item => item.id)).toEqual(['user'])
  })

  it('keeps normal user and assistant turns separate', () => {
    const result = collapseAssistantRetries([
      message('user-1', 'user'),
      message('assistant-1', 'assistant'),
      message('user-2', 'user'),
      message('assistant-2', 'assistant'),
    ], false)

    expect(result).toHaveLength(4)
  })
})

describe('send failure messages', () => {
  it('keeps one user bubble and appends one visible error', () => {
    const userTurn: Msg = {
      id: 'optimistic-user',
      role: 'user',
      state: 'sent',
      content: '@agent:ecc/agent-evaluatorbonjour',
      ts: '2026-09-29T20:31:10Z',
    }
    const result = messagesAfterSendFailure(
      [userTurn],
      userTurn,
      'Erreur : agent introuvable',
      'send-error',
      '2026-09-29T20:31:11Z',
    )

    expect(result.filter(item => item.role === 'user')).toHaveLength(1)
    expect(result.find(item => item.id === 'optimistic-user')?.persisted).toBe(true)
    expect(result[result.length - 1]?.content).toBe('Erreur : agent introuvable')
  })

  it('preserves a transient send error after database history reloads', () => {
    const loaded = [message('persisted-user', 'user')]
    const error = { ...message('send-error', 'assistant', 'error'), content: 'Erreur : agent introuvable' }

    expect(retainTransientSendErrors(loaded, [error])).toEqual([loaded[0], error])
  })
})

describe('assistant content sanitization', () => {
  it('hides historical GoalEvaluator diagnostics', () => {
    expect(sanitizeAssistantContent(
      'GoalEvaluator a refusé la clôture (incomplete) : Objectif multi-étapes sans plan structuré vérifiable.',
    )).toBe('La tâche n’a pas pu être finalisée correctement.')
  })

  it('removes the backend error wrapper from a useful message', () => {
    expect(sanitizeAssistantContent(
      'Bob execution failed: La tâche n’a pas pu aboutir.',
    )).toBe('La tâche n’a pas pu aboutir.')
  })

  it('keeps normal assistant answers unchanged', () => {
    expect(sanitizeAssistantContent('Présentation créée.')).toBe('Présentation créée.')
  })

  it('hides a truncated bob-result machine envelope', () => {
    expect(sanitizeAssistantContent(
      'Test réussi.\n\n<bob-result>{"deliverables":[],"verification":{"status":"passed"}}</',
    )).toBe('Test réussi.')
  })

  it('hides a malformed shortened machine envelope', () => {
    expect(sanitizeAssistantContent(
      'Résumé utile.\n\n<b-result>{"deliverables":[],"verification":{"status":"passed"}}</',
    )).toBe('Résumé utile.')
  })
})
