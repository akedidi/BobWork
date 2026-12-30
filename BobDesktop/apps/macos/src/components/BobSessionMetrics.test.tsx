import { render, screen, cleanup } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { setTestLocale } from '../i18n'
import { BobSessionMetrics, BobSessionClosure, nativeNumber } from './BobSessionMetrics'
afterEach(() => { cleanup(); setTestLocale(null) })
describe('native Bob measurements', () => {
  it('distinguishes unavailable native duration from measured harness duration', () => {
    setTestLocale('fr')
    render(<BobSessionMetrics payload={{ reportedDurationMs: null, harnessDurationMs: 1200, reportedCost: 0.3, currency: 'XXX', tokens: { inputTokens: 50 } }} />)
    expect(screen.getByText('Durée fournie par Bob')).toBeInTheDocument()
    expect(screen.getAllByText('Indisponible').length).toBeGreaterThan(0)
    expect(screen.getByText(/unité non précisée/)).toBeInTheDocument()
    expect(screen.queryByText(/USD|Bobcoins/)).not.toBeInTheDocument()
    expect(screen.getByText('50')).toBeInTheDocument()
  })
  it('shows an explicit zero and rejects invalid numeric values', () => {
    expect(nativeNumber(0)).toBe(0)
    for (const value of [null, undefined, '5', -1, NaN, Infinity]) expect(nativeNumber(value)).toBeUndefined()
  })
  it('shows unconfirmed closure without claiming the hooks completed', () => {
    setTestLocale('fr')
    render(<BobSessionClosure payload={{ status: 'timed_out' }} />)
    expect(screen.getByText(/Non confirmée/)).toBeInTheDocument()
  })
})
