import { useEffect, useRef, useState } from 'react'
import { X } from 'lucide-react'
import { applyConversationRestore, getCodeReviewOptions, previewConversationRestore, runCodeReview, stopTask, type CodeReview, type CodeReviewOptions, type RestorePreview, type RestoreResult, type ReviewFinding } from '../../lib/ipc'
import { useT } from '../../i18n'
import { errorMessage } from '../../lib/errorMessage'
import './CodeWorkbench.css'

export function CodeLocation({ path, content, line, endLine = line }: { path: string; content: string; line: number; endLine?: number }) {
  const t = useT()
  const selected = useRef<HTMLDivElement>(null)
  useEffect(() => { selected.current?.scrollIntoView({ block: 'center' }) }, [path, line, endLine])
  const lines = content.split('\n')
  const start = Math.max(0, line - 31)
  const end = Math.min(lines.length, endLine + 60)
  return <section className="code-location" aria-label={`${path}:${line}`}>
    <header><strong>{path}</strong><span>{t('codeWorkbench.line', { line })}</span></header>
    <p>{t('codeWorkbench.frozenVersion')}</p>
    <div className="code-location-lines">{lines.slice(start, end).map((text, index) => {
      const number = start + index + 1
      return <div key={number} ref={number === line ? selected : undefined} data-line={number} data-selected={number >= line && number <= endLine || undefined}>
        <span aria-hidden="true">{number}</span><code>{text || ' '}</code>
      </div>
    })}</div>
  </section>
}

function Shell({ title, onClose, children, wide = false }: { title: string; onClose: () => void; children: React.ReactNode; wide?: boolean }) {
  const t = useT()
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null
    ref.current?.focus()
    return () => { previous?.focus() }
  }, [])
  return <div className="code-workbench-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div ref={ref} tabIndex={-1} role="dialog" aria-modal="true" aria-label={title} className={`code-workbench-dialog${wide ? ' is-wide' : ''}`} onKeyDown={event => {
      if (event.key === 'Escape') { event.stopPropagation(); onClose() }
      if (event.key === 'Tab') {
        const items = ref.current?.querySelectorAll<HTMLElement>('button:not(:disabled),select,input,[tabindex="0"]')
        const first = items?.[0]; const last = items?.[items.length - 1]
        if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus() }
        else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus() }
      }
    }}>
      <header className="code-workbench-heading"><h2>{title}</h2><button type="button" className="icon-btn" onClick={onClose} aria-label={t('common.close')}><X size={18} /></button></header>
      {children}
    </div>
  </div>
}

export function CodeReviewDialog({ conversationId, onClose }: { conversationId: string; onClose: () => void }) {
  const t = useT()
  const [options, setOptions] = useState<CodeReviewOptions | null>(null)
  const [reference, setReference] = useState('')
  const [include, setInclude] = useState(true)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [review, setReview] = useState<CodeReview | null>(null)
  const [selected, setSelected] = useState<ReviewFinding | null>(null)
  const active = useRef(true)
  const request = useRef<string | null>(null)
  useEffect(() => {
    active.current = true
    void (async () => { try { const value = await getCodeReviewOptions(conversationId); if (active.current) { setOptions(value); setReference(value.defaultReference) } } catch (e) { if (active.current) setError(errorMessage(e)) } })()
    return () => { active.current = false; if (request.current) void stopTask(`review_${request.current}`).catch(() => {}) }
  }, [conversationId])
  const run = async () => {
    setBusy(true); setError(''); setReview(null); setSelected(null)
    const id = crypto.randomUUID(); request.current = id
    try { const value = await runCodeReview(conversationId, reference, include, id); if (active.current && request.current === id) setReview(value) }
    catch (e) { if (active.current) setError(errorMessage(e)) }
    finally { if (active.current) setBusy(false); request.current = null }
  }
  const groups = new Map<string, ReviewFinding[]>()
  for (const finding of review?.findings ?? []) groups.set(finding.path, [...(groups.get(finding.path) ?? []), finding])
  const file = review?.files.find(file => file.path === selected?.path)
  const source = selected?.side === 'old' ? file?.oldText : file?.newText
  return <Shell title={t('codeWorkbench.review')} onClose={onClose} wide>
    <div className="code-workbench-controls">
      <label>{t('codeWorkbench.reference')}<select aria-label={t('codeWorkbench.reference')} value={reference} disabled={!options || busy} onChange={event => setReference(event.target.value)}>
        {options?.references.map(reference => <option key={reference} value={reference}>{reference.replace(/^refs\/(heads|remotes)\//, '')}</option>)}
      </select></label>
      <label className="code-workbench-checkbox"><input type="checkbox" checked={include} disabled={busy} onChange={event => setInclude(event.target.checked)} />{t('codeWorkbench.includeUncommitted')}</label>
      <button type="button" className="primary-btn" disabled={!reference || busy} onClick={() => void run()}>{busy ? t('codeWorkbench.reviewing') : t('codeWorkbench.startReview')}</button>
    </div>
    <p className="code-workbench-note">{t('codeWorkbench.reviewScope')}</p>
    {error && <p role="alert" className="code-workbench-error">{error}</p>}
    {busy && <p role="status">{t('codeWorkbench.reviewing')}</p>}
    {review && <div className="code-review-results">
      <div className="code-review-findings">
        <p>{t('codeWorkbench.comparison', { base: review.baseCommit.slice(0, 8), head: review.headCommit.slice(0, 8) })}</p>
        {!review.findings.length && <p role="status">{t(review.files.length ? 'codeWorkbench.noFindings' : review.skipped.length ? 'codeWorkbench.noAnalyzableChanges' : 'codeWorkbench.noChanges')}</p>}
        {review.rejectedFindings > 0 && <p role="alert">{t('codeWorkbench.rejectedFindings', { count: review.rejectedFindings })}</p>}
        {review.skipped.length > 0 && <details><summary>{t('codeWorkbench.skippedFiles', { count: review.skipped.length })}</summary><ul>{review.skipped.map(path => <li key={path}>{path}</li>)}</ul></details>}
        {Array.from(groups).map(([path, findings]) => <section key={path}><h3>{path}</h3>{findings.map((finding, index) => <button type="button" className="code-review-finding" key={`${finding.line}-${index}`} onClick={() => setSelected(finding)}>
          <span className={`finding-severity ${finding.severity}`}>{t(`codeWorkbench.severity_${finding.severity}`)} · {t('codeWorkbench.line', { line: finding.line })}</span>
          <strong>{finding.title}</strong><span>{finding.body}</span>
        </button>)}</section>)}
      </div>
      {selected && typeof source === 'string' && <CodeLocation path={selected.path} content={source} line={selected.line} endLine={selected.endLine ?? selected.line} />}
    </div>}
  </Shell>
}

export function RestoreConversationDialog({ conversationId, messageId, onClose, onRestored }: { conversationId: string; messageId: string; onClose: () => void; onRestored: (result: RestoreResult) => void }) {
  const t = useT()
  const [preview, setPreview] = useState<RestorePreview | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [loading, setLoading] = useState(true)
  const active = useRef(true)
  const refresh = async () => {
    setLoading(true); setError(''); setPreview(null)
    try { const value = await previewConversationRestore(conversationId, messageId); if (active.current) setPreview(value) }
    catch (e) { if (active.current) setError(errorMessage(e)) }
    finally { if (active.current) setLoading(false) }
  }
  useEffect(() => { active.current = true; void refresh(); return () => { active.current = false } }, [conversationId, messageId])
  const restore = async () => {
    if (!preview?.available || busy) return
    setBusy(true); setError('')
    try { const value = await applyConversationRestore(conversationId, preview.id); if (active.current) onRestored(value) }
    catch (e) { if (active.current) { setError(errorMessage(e)); setPreview(null) } }
    finally { if (active.current) setBusy(false) }
  }
  return <Shell title={t('codeWorkbench.restoreTitle')} onClose={() => { if (!busy) onClose() }}>
    <p>{t('codeWorkbench.restoreMeaning')}</p>
    <p className="code-workbench-note">{t('codeWorkbench.externalLimits')}</p>
    <p className="code-workbench-note">{t('codeWorkbench.fileLimits')}</p>
    {error && <p role="alert" className="code-workbench-error">{error}</p>}
    {loading && <p role="status">{t('common.loading')}</p>}
    {preview && <>
      <blockquote>{preview.draft.slice(0, 200)}</blockquote>
      <p>{t('codeWorkbench.messagesRemoved', { count: preview.messagesToRemove })}</p>
      {preview.reason && <p role="alert" className="code-workbench-error">{preview.reason}</p>}
      <ul className="code-restore-files">{preview.files.map(file => <li key={file.path} data-conflict={file.conflict || undefined}>
        <strong>{file.path}</strong><span>{t(`codeWorkbench.change_${file.changeType}`)}</span>{file.reason && <p>{file.reason}</p>}
      </li>)}</ul>
      {!preview.files.length && <p>{t('codeWorkbench.noFileChanges')}</p>}
      <p className="code-workbench-note">{t('codeWorkbench.backupNotice')} <code>{preview.recoveryDirectory}</code></p>
    </>}
    <footer className="code-workbench-footer">
      <button type="button" className="secondary-btn" disabled={busy || loading} onClick={() => void refresh()}>{t('codeWorkbench.refresh')}</button>
      <button type="button" className="secondary-btn" disabled={busy} onClick={onClose}>{t('common.cancel')}</button>
      <button type="button" className="primary-btn" disabled={busy || loading || !preview?.available} onClick={() => void restore()}>{busy ? t('codeWorkbench.restoring') : t('codeWorkbench.confirmRestore')}</button>
    </footer>
  </Shell>
}
