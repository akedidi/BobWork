import type { Plugin, WorkspaceSkill } from '@bob-work/shared-types'

/** Canonical slugs that also identify a native plugin. */
const BUILTIN_PLUGIN_SLUGS = new Set([
  'bob-work-computer-use',
  'bob-work-chrome-control',
  'bob-work-documents',
  'bob-work-docling',
  'bob-work-microsoft-word',
  'bob-work-microsoft-powerpoint',
  'bob-work-microsoft-excel',
  'bob-work-microsoft-onenote',
  'ibm-agentic-designer',
  'ibm-agentic-consultant',
  'ibm-agentic-rfp',
  'ibm-agentic-product-manager',
  'ibm-agentic-delivery-manager',
  'ibm-agentic-change-manager',
  'ibm-agentic-solution-architect',
  'bob-work-github',
  'bob-work-slack',
  'bob-work-monday',
  'bob-work-outlook-mail',
  'bob-work-outlook-calendar',
  'bob-work-teams',
  'bob-work-onedrive',
  'bob-work-meeting-minutes',
  'codegraph',
  'map-tools',
])

/** Native skills, including first-party aliases deployed by older plugin versions. */
export const BUILTIN_SKILL_SLUGS = new Set([
  ...BUILTIN_PLUGIN_SLUGS,
  'excel-helper',
  'bob-work-ibm-pursuit',
  'cloud-architect-agent',
  'docling',
  'bob-rh-recruiting',
  'hr-recruiting',
  'redacteur-juridique',
  'orca-cli',
  'computer-use',
  'find-skills',
  'orchestration',
  'skill-creator',
  'plugin-creator',
  'agent-review',
  'capability-router',
  'image-annotate',
])

export function isBuiltinSkill(skill: Pick<WorkspaceSkill, 'slug' | 'builtin'>): boolean {
  // The backend derives ownership from deployment markers on disk. Keep the
  // slug catalog only as a compatibility fallback for older payloads that did
  // not expose `builtin` yet.
  if (typeof skill.builtin === 'boolean') return skill.builtin
  return BUILTIN_SKILL_SLUGS.has(skill.slug)
}

export function isIcaSkill(skill: Pick<WorkspaceSkill, 'scope' | 'slug'>): boolean {
  return skill.scope === 'global-ica'
}

export function isBuiltinPlugin(plugin: Pick<Plugin, 'id' | 'manifest'>): boolean {
  if (plugin.id.startsWith('builtin-')) return true
  const manifest = plugin.manifest as { builtin?: boolean; slug?: string } | undefined
  if (manifest?.builtin) return true
  return Boolean(manifest?.slug && BUILTIN_PLUGIN_SLUGS.has(manifest.slug))
}

export function isIcaPlugin(plugin: Pick<Plugin, 'id' | 'manifest'>): boolean {
  const id = plugin.id.trim().toLocaleLowerCase()
  const manifest = plugin.manifest as unknown as Record<string, unknown> | undefined
  const productFamily = `${manifest?.productFamily ?? ''}`.trim().toLocaleLowerCase()
  const runtimeFamily = `${manifest?.runtimeFamily ?? ''}`.trim().toLocaleLowerCase()
  return id.startsWith('builtin-ica-')
    || productFamily === 'ica'
    || runtimeFamily === 'ica'
}

export function preferIcaItems<T>(items: T[], isIca: (item: T) => boolean, prefer: boolean): T[] {
  if (!prefer) return items
  const ica: T[] = []
  const rest: T[] = []
  for (const item of items) {
    if (isIca(item)) ica.push(item)
    else rest.push(item)
  }
  return [...ica, ...rest]
}

export type SkillListSectionId = 'personal' | 'ica' | 'builtin'

export type SkillListSection = {
  id: SkillListSectionId
  titleKey: 'skills.sectionYours' | 'skills.sectionIca' | 'skills.sectionBuiltin'
  skills: WorkspaceSkill[]
}

export function groupSkillsForDisplay(skills: WorkspaceSkill[]): SkillListSection[] {
  const personal: WorkspaceSkill[] = []
  const ica: WorkspaceSkill[] = []
  const builtin: WorkspaceSkill[] = []
  for (const skill of skills) {
    if (isIcaSkill(skill)) ica.push(skill)
    else if (isBuiltinSkill(skill)) builtin.push(skill)
    else personal.push(skill)
  }
  return ([
    { id: 'personal' as const, titleKey: 'skills.sectionYours' as const, skills: sortSkillsForDisplay(personal) },
    { id: 'ica' as const, titleKey: 'skills.sectionIca' as const, skills: sortSkillsForDisplay(ica) },
    { id: 'builtin' as const, titleKey: 'skills.sectionBuiltin' as const, skills: sortSkillsForDisplay(builtin) },
  ] satisfies SkillListSection[]).filter(section => section.skills.length > 0)
}

/** Non-builtin plugins first (newest updatedAt), then builtins (newest updatedAt). */
export function sortPluginsForDisplay<T extends Pick<Plugin, 'id' | 'manifest' | 'createdAt' | 'name'> & { updatedAt?: string }>(plugins: T[]): T[] {
  return [...plugins].sort((left, right) => {
    const leftBuiltin = isBuiltinPlugin(left)
    const rightBuiltin = isBuiltinPlugin(right)
    if (leftBuiltin !== rightBuiltin) return leftBuiltin ? 1 : -1
    const leftStamp = left.updatedAt || left.createdAt || ''
    const rightStamp = right.updatedAt || right.createdAt || ''
    const byUpdated = rightStamp.localeCompare(leftStamp)
    if (byUpdated !== 0) return byUpdated
    return left.name.localeCompare(right.name)
  })
}

/** Non-builtin skills first (newest updatedAt/createdAt), then builtins. */
export function sortSkillsForDisplay<T extends Pick<WorkspaceSkill, 'slug' | 'name' | 'builtin' | 'createdAt' | 'updatedAt'>>(
  skills: T[],
): T[] {
  return [...skills].sort((left, right) => {
    const leftBuiltin = isBuiltinSkill(left)
    const rightBuiltin = isBuiltinSkill(right)
    if (leftBuiltin !== rightBuiltin) return leftBuiltin ? 1 : -1
    const leftStamp = left.updatedAt || left.createdAt || ''
    const rightStamp = right.updatedAt || right.createdAt || ''
    const byUpdated = rightStamp.localeCompare(leftStamp)
    if (byUpdated !== 0) return byUpdated
    return left.name.localeCompare(right.name)
  })
}
