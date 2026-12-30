import type { BobMode } from '@bob-work/shared-types'
import TaskPermissionsPanel, { taskApprovalSnapshot } from './TaskPermissionsPanel'

interface Props {
  selectedMode?: BobMode
  mcpEnabled: boolean
  subagentsEnabled: boolean
  /** @deprecated ignored — Bob and Agno share the same checklist */
  icaRuntime?: boolean
}

export default function ComposerPermissionsMenu({
  selectedMode,
  mcpEnabled,
  subagentsEnabled,
}: Props) {
  return (
    <TaskPermissionsPanel
      selectedMode={selectedMode}
      mcpEnabled={mcpEnabled}
      subagentsEnabled={subagentsEnabled}
    />
  )
}

export { taskApprovalSnapshot }
