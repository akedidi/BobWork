import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import BotProactivityCard from './BotProactivityCard'

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  save: vi.fn(),
  listen: vi.fn().mockResolvedValue(() => undefined),
}))

vi.mock('@tauri-apps/api/event', () => ({ listen: mocks.listen }))
vi.mock('../../lib/ipc', () => ({
  getMovesSnapshot: mocks.get,
  saveMovesSettings: mocks.save,
}))

const base = {
  enabled: false,
  instructions: '',
  autonomy: 'suggest',
  includeTasks: true,
  includeProjects: true,
  includeConversations: false,
  includeMemory: false,
  includeIntegrations: true,
  projectIds: [] as string[],
  dailyEvaluationLimit: 8,
  dailyMoveLimit: 6,
  minimumConfidence: 0.75,
  quietHoursEnabled: true,
  quietStartHour: 22,
  quietEndHour: 8,
  timezone: 'UTC',
  notifications: true,
  remindersEnabled: true,
  approvalReminderMinutes: 15,
  blockerReminderMinutes: 60,
  reminderDailyLimit: 4,
  projectIdeasEnabled: true,
  tipDailyLimit: 2,
  cloudAlwaysOnOptIn: false,
  jobWatchEnabled: false,
  revision: 1,
}

describe('BotProactivityCard', () => {
  beforeEach(() => {
    mocks.get.mockReset()
    mocks.save.mockReset()
    mocks.get.mockResolvedValue({ settings: { ...base } })
    mocks.save.mockImplementation(async (settings: typeof base) => ({
      ...settings,
      revision: settings.revision + 1,
    }))
  })

  it('loads and disables proactivity from Settings', async () => {
    mocks.get.mockResolvedValue({ settings: { ...base, enabled: true } })
    render(<BotProactivityCard t={key => key} />)
    const toggle = await screen.findByLabelText(/settings\.botProactivityEnable/)
    await waitFor(() => expect(toggle).toBeChecked())
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith(
        expect.objectContaining({ enabled: false, revision: 1 }),
      ),
    )
  })

  it('enabling turns on history and integrations sources', async () => {
    render(<BotProactivityCard t={key => key} />)
    const toggle = await screen.findByLabelText(/settings\.botProactivityEnable/)
    await waitFor(() => expect(toggle).not.toBeChecked())
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith(
        expect.objectContaining({
          enabled: true,
          includeConversations: true,
          projectIdeasEnabled: true,
          includeIntegrations: true,
        }),
      ),
    )
  })

  it('enables job watch from Settings while proactivity is on', async () => {
    mocks.get.mockResolvedValue({ settings: { ...base, enabled: true } })
    render(<BotProactivityCard t={key => key} />)
    const toggle = await screen.findByLabelText(/settings\.botProactivityJobWatch/)
    await waitFor(() => expect(toggle).not.toBeChecked())
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith(
        expect.objectContaining({ jobWatchEnabled: true, enabled: true, revision: 1 }),
      ),
    )
  })
})
