import type { Plugin, PluginCategory } from '@bob-work/shared-types';
import { isBuiltinPlugin, isIcaPlugin } from './builtinCatalog';
import { getActiveLocale } from '../i18n';
import { translate } from '../i18n/translate';

function t(key: string) {
  return translate(getActiveLocale(), key);
}

export type PluginMetadata = {
  builtin?: boolean;
  icon?: string;
  slug?: string;
  requiresIntegration?: string;
  agentic?: boolean;
  instructions?: string;
  content?: string;
  capabilities?: string[];
  permissions?: Array<{ type?: string; description?: string }>;
  mcpServers?: Record<string, unknown>;
  integrations?: Array<{ provider?: string; displayName?: string; authType?: string; optional?: boolean }>;
  browserExtensions?: Array<{ id?: string; displayName?: string; capability?: string; required?: boolean }>;
  hooks?: unknown[];
  scheduledTaskTemplates?: unknown[];
  /** Open Workflow Specification (Serverless Workflow) 1.0 documents. */
  workflows?: Array<{
    document?: {
      dsl?: string
      namespace?: string
      name?: string
      version?: string
      title?: string
      summary?: string
    }
    do?: Array<Record<string, { metadata?: { description?: string }; call?: string; run?: unknown; set?: unknown } & Record<string, unknown>>>
    schedule?: { cron?: string; every?: unknown; on?: unknown }
  }>;
  releaseNotes?: string;
  connectorStrategy?: { tiers?: Array<{ id?: string; kind?: string; provider?: string; required?: boolean; auth?: string }>; explored?: string[]; fallback?: string };
  resources?: Array<{ kind?: string; label?: string; optional?: boolean; provider?: string; notes?: string; script?: string; runtimeId?: string; command?: string }>;
  /** Objects (IBM-style) or string paths/names (prompt-created plugins). */
  skills?: Array<string | { name?: string; displayName?: string; description?: string; path?: string }>;
  agents?: Array<string | { id?: string; name?: string; displayName?: string; description?: string; path?: string; tools?: string[] | string; model?: string }>;
  teams?: Array<string | { id?: string; name?: string; displayName?: string; description?: string; path?: string; members?: unknown[] }>;
  bundledContent?: {
    instructions?: Array<{ label?: string; path?: string }>
    referenceDocs?: number
    scripts?: number
    icons?: {
      total?: number
      providers?: Record<string, number>
    }
  };
  specializedMode?: { allowedSkills?: string[] };
};

export type PluginSkillRef = {
  name: string
  displayName: string
  description: string
  path?: string
};

export type PluginAgentRef = {
  id: string
  name: string
  description: string
  path?: string
  tools: string[]
  model?: string
  kind: 'agent' | 'team'
};

export function pluginAgentsOf(manifest: PluginMetadata): PluginAgentRef[] {
  const output: PluginAgentRef[] = []
  const append = (entries: PluginMetadata['agents'] | PluginMetadata['teams'], kind: 'agent' | 'team') => {
    if (!Array.isArray(entries)) return
    for (const entry of entries) {
      const raw = typeof entry === 'string' ? { path: entry } : entry
      if (!raw || typeof raw !== 'object') continue
      const path = typeof raw.path === 'string' ? raw.path : undefined
      const fallback = path
        ? skillNameFromPath(path).replace(/\.(?:md|markdown|ya?ml|json)$/i, '')
        : ''
      const id = (typeof raw.id === 'string' && raw.id.trim())
        || (typeof raw.name === 'string' && raw.name.trim())
        || fallback
      if (!id) continue
      const name = (typeof raw.displayName === 'string' && raw.displayName.trim())
        || (typeof raw.name === 'string' && raw.name.trim())
        || humanizeTaskName(id)
      const tools = Array.isArray((raw as any).tools)
        ? (raw as any).tools.filter((tool: unknown): tool is string => typeof tool === 'string')
        : typeof (raw as any).tools === 'string'
          ? (raw as any).tools.split(',').map((tool: string) => tool.trim()).filter(Boolean)
          : []
      output.push({
        id,
        name,
        description: typeof raw.description === 'string' ? raw.description : '',
        path,
        tools,
        model: typeof (raw as any).model === 'string' ? (raw as any).model : undefined,
        kind,
      })
    }
  }
  append(manifest.agents, 'agent')
  append(manifest.teams, 'team')
  return output
}

export type PluginWorkflowRef = {
  id: string
  name: string
  description: string
  trigger?: string
  schedule?: string
  steps: Array<{ id: string; name: string; description?: string; uses?: string }>
  /** Open Workflow DSL version from `document.dsl`, e.g. `1.0.0`. */
  dsl: string
};

/** Open Workflow Specification / Serverless Workflow 1.0. */
export const PLUGIN_WORKFLOW_DSL = '1.0.0';

function humanizeTaskName(id: string): string {
  return id
    .replace(/[-_]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/^\w/, (char) => char.toLocaleUpperCase())
}

function taskUsesHint(task: Record<string, unknown> | undefined): string | undefined {
  if (!task || typeof task !== 'object') return undefined
  if (typeof task.call === 'string' && task.call.trim()) return `call:${task.call.trim()}`
  if (task.run && typeof task.run === 'object') {
    const run = task.run as Record<string, unknown>
    if (run.shell) return 'run:shell'
    if (run.script) return 'run:script'
    if (run.container) return 'run:container'
    if (run.workflow) return 'run:workflow'
    return 'run'
  }
  if (task.set !== undefined) return 'set'
  return undefined
}

/** Normalize Open Workflow Specification documents for the Plugins detail panel. */
export function pluginWorkflowsOf(manifest: PluginMetadata): PluginWorkflowRef[] {
  const raw = manifest.workflows
  if (!Array.isArray(raw) || raw.length === 0) return []
  const seen = new Set<string>()
  const out: PluginWorkflowRef[] = []
  for (const entry of raw) {
    if (!entry || typeof entry !== 'object') continue
    const document = entry.document
    if (!document || typeof document !== 'object') continue
    const id = typeof document.name === 'string' ? document.name.trim() : ''
    if (!id) continue
    const key = id.toLocaleLowerCase()
    if (seen.has(key)) continue
    seen.add(key)
    const title = typeof document.title === 'string' ? document.title.trim() : ''
    const summary = typeof document.summary === 'string' ? document.summary.trim() : ''
    const dsl = typeof document.dsl === 'string' && document.dsl.trim()
      ? document.dsl.trim()
      : PLUGIN_WORKFLOW_DSL
    const scheduleObj = entry.schedule && typeof entry.schedule === 'object' ? entry.schedule : undefined
    const cron = typeof scheduleObj?.cron === 'string' ? scheduleObj.cron.trim() : ''
    let trigger: string | undefined
    let schedule: string | undefined
    if (cron) {
      trigger = 'schedule'
      schedule = cron
    } else if (scheduleObj?.every !== undefined) {
      trigger = 'schedule'
      schedule = typeof scheduleObj.every === 'string' ? scheduleObj.every : 'interval'
    } else if (scheduleObj?.on !== undefined) {
      trigger = 'event'
    } else {
      trigger = 'chat'
    }
    const steps = Array.isArray(entry.do)
      ? entry.do.flatMap((item, index) => {
          if (!item || typeof item !== 'object') return []
          const keys = Object.keys(item)
          if (keys.length !== 1) return []
          const stepId = keys[0]
          const task = item[stepId] as Record<string, unknown> | undefined
          const metadata = task?.metadata && typeof task.metadata === 'object'
            ? task.metadata as { description?: string }
            : undefined
          const description = typeof metadata?.description === 'string'
            ? metadata.description.trim() || undefined
            : undefined
          return [{
            id: stepId || `step-${index + 1}`,
            name: humanizeTaskName(stepId || `step-${index + 1}`),
            description,
            uses: taskUsesHint(task),
          }]
        })
      : []
    out.push({
      id,
      name: title || id,
      description: summary,
      trigger,
      schedule,
      steps,
      dsl,
    })
  }
  return out
}

/** Derive a stable skill id from a relative path like `skills/foo/SKILL.md`. */
export function skillNameFromPath(path: string): string {
  const normalized = path.trim().replace(/\\/g, '/')
  const parts = normalized.split('/').filter(Boolean)
  if (parts.length >= 2 && parts[parts.length - 1].toLocaleLowerCase() === 'skill.md') {
    return parts[parts.length - 2]
  }
  const file = parts[parts.length - 1] ?? normalized
  return file.replace(/\.md$/i, '') || normalized
}

function pushSkill(
  skills: PluginSkillRef[],
  seen: Set<string>,
  candidate: { name: string; displayName?: string; description?: string; path?: string },
) {
  const name = candidate.name.trim()
  if (!name) return
  const key = name.toLocaleLowerCase()
  if (seen.has(key)) return
  seen.add(key)
  skills.push({
    name,
    displayName: candidate.displayName?.trim() || name,
    description: candidate.description?.trim() || '',
    path: candidate.path?.trim() || undefined,
  })
}

export function pluginSkillsOf(manifest: PluginMetadata): PluginSkillRef[] {
  const seen = new Set<string>()
  const skills: PluginSkillRef[] = []
  for (const skill of manifest.skills ?? []) {
    if (typeof skill === 'string') {
      const raw = skill.trim()
      if (!raw) continue
      const looksLikePath = raw.includes('/') || /\.md$/i.test(raw)
      if (looksLikePath) {
        const name = skillNameFromPath(raw)
        pushSkill(skills, seen, { name, displayName: name, path: raw })
      } else {
        pushSkill(skills, seen, { name: raw, displayName: raw })
      }
      continue
    }
    const path = skill.path?.trim()
    const name = skill.name?.trim() || (path ? skillNameFromPath(path) : '')
    pushSkill(skills, seen, {
      name,
      displayName: skill.displayName?.trim() || name,
      description: skill.description?.trim() || '',
      path,
    })
  }
  for (const allowed of manifest.specializedMode?.allowedSkills ?? []) {
    pushSkill(skills, seen, { name: allowed, displayName: allowed })
  }
  return skills
}

export function catalogSlugForPluginSkill(
  skillName: string,
  catalog: Array<{ slug: string; name: string; childSkills?: Array<{ slug: string; name: string }> }>,
  parentSlug?: string,
): { slug: string; kind: 'skill' | 'plugin-skill' } | null {
  const needle = skillName.trim().toLocaleLowerCase()
  if (!needle) return null
  const exact = catalog.find(item =>
    item.slug.toLocaleLowerCase() === needle || item.name.toLocaleLowerCase() === needle)
  if (exact) return { slug: exact.slug, kind: 'skill' }
  for (const item of catalog) {
    const nested = item.childSkills?.find(child =>
      child.slug.toLocaleLowerCase() === needle
      || child.slug.toLocaleLowerCase().endsWith(`/${needle}`)
      || child.name.toLocaleLowerCase() === needle)
    if (nested) return { slug: nested.slug, kind: 'skill' }
  }
  const suffix = catalog.find(item => item.slug.toLocaleLowerCase().endsWith(`-${needle}`))
  if (suffix) return { slug: suffix.slug, kind: 'skill' }
  const parent = parentSlug?.trim().toLocaleLowerCase()
  if (!parent) return null
  const parentMatch = catalog.find(item => item.slug.toLocaleLowerCase() === parent)
  if (parentMatch) {
    const nestedUnderParent = parentMatch.childSkills?.find(child =>
      child.slug.toLocaleLowerCase().endsWith(`/${needle}`)
      || child.name.toLocaleLowerCase() === needle)
    if (nestedUnderParent) return { slug: nestedUnderParent.slug, kind: 'skill' }
    return { slug: parentMatch.slug, kind: 'plugin-skill' }
  }
  return null
}

export const permissionLabel = (permission: { type?: string; description?: string }) => ({
  'file.read': t('plugins.permFileRead'),
  'file.write': t('plugins.permFileWrite'),
  'file.delete': t('plugins.permFileDelete'),
  'network.request': t('plugins.permNetwork'),
  'command.execute': t('plugins.permCommand'),
  'mcp.connect': t('plugins.permMcp'),
  'hook.execute': t('plugins.permHook'),
  'browser.control': t('plugins.permBrowser'),
}[permission.type ?? ''] ?? permission.description ?? t('plugins.permFallback'));

export const capabilityLabel = (capability: string) => {
  const [kind, action] = capability.split('.');
  const object = ({
    document: t('plugins.capObjectDocuments'),
    docx: t('plugins.capObjectWord'),
    pptx: t('plugins.capObjectPpt'),
    xlsx: t('plugins.capObjectExcel'),
    onenote: t('plugins.capObjectOnenote'),
    formula: t('plugins.capObjectFormulas'),
    preview: t('plugins.capObjectFiles'),
  } as Record<string, string>)[kind] ?? kind;
  const verb = ({
    read: t('plugins.capVerbRead'),
    create: t('plugins.capVerbCreate'),
    edit: t('plugins.capVerbEdit'),
    convert: t('plugins.capVerbConvert'),
    write: t('plugins.capVerbWrite'),
    prepare: t('plugins.capVerbPrepare'),
    verify: t('plugins.capVerbVerify'),
  } as Record<string, string>)[action] ?? (kind === 'preview' ? t('plugins.capVerbPreview') : t('plugins.capVerbUse'));
  return `${verb} ${object}`;
};

/**
 * Several technical capabilities can intentionally belong to the same product
 * family (for example `qiskit.circuit.create` and `qiskit.visualize`).  The
 * detail panel, however, presents a human label rather than the internal
 * capability identifier. Keep that friendly list concise and stable.
 */
export function friendlyCapabilities(capabilities: readonly string[] | undefined): string[] {
  const seen = new Set<string>();
  const labels: string[] = [];
  for (const capability of capabilities ?? []) {
    if (capability === 'prompt') continue;
    const label = capabilityLabel(capability);
    const key = label.trim().toLocaleLowerCase();
    if (!label.trim() || seen.has(key)) continue;
    seen.add(key);
    labels.push(label);
  }
  return labels;
}

export const metadataOf = (plugin: Plugin) => plugin.manifest as unknown as PluginMetadata;
export const isEnabled = (plugin: Plugin) => plugin.installState === 'installed';

/** Catalog builtins (id `builtin-*`) cannot be deleted; agentic/personal copies can. */
export const isProtectedBuiltin = (plugin: Plugin) => isBuiltinPlugin(plugin);

export const pluginKindLabel = (plugin: Plugin) => {
  if (isIcaPlugin(plugin)) return t('plugins.kindIca');
  if (isProtectedBuiltin(plugin)) return t('plugins.kindBuiltin');
  // `agentic` records how the bundle was created; `scope` is what the user owns.
  // A prompt-created plugin is therefore personal, not a separate catalog kind.
  if (plugin.scope === 'personal') return t('plugins.kindPersonal');
  const manifest = metadataOf(plugin);
  if (manifest.agentic) return t('plugins.kindAgentic');
  return t('plugins.kindPersonal');
};

export const pluginMentionId = (plugin: Plugin) => {
  // Built-in ICA packs have a catalog identity that is intentionally more
  // specific than their short display slug. Keep that stable identity in
  // prompt mentions so it cannot collide with a personal plugin.
  if (isIcaPlugin(plugin) && isProtectedBuiltin(plugin)) return plugin.id;
  const slug = metadataOf(plugin).slug?.trim();
  return plugin.scope === 'personal' && slug ? slug : plugin.id;
};

export const nextPatchVersion = (version: string) => {
  const match = /^(\d+)\.(\d+)\.(\d+)/.exec(version);
  return match ? `${match[1]}.${match[2]}.${Number(match[3]) + 1}` : '1.0.1';
};

export function resourceKindLabel(kind: string): string {
  return ({
    integration: t('plugins.resourceAccount'),
    api: t('plugins.resourceApiToken'),
    mcp: t('plugins.resourceMcpBridge'),
    automation: t('plugins.resourceAutomation'),
    calendar: t('plugins.resourceCalendar'),
    mail: t('plugins.resourceMail'),
  }[kind] ?? kind);
}

export function collectPluginResources(plugin: Plugin): { kind: string; label: string; count: number }[] {
  const meta = metadataOf(plugin);
  const resources: { kind: string; label: string; count: number }[] = [];

  if (meta.integrations) {
    const required = meta.integrations.filter(i => !i.optional).length;
    if (required > 0) resources.push({ kind: 'integration', label: t('plugins.resourceAccountsRequired'), count: required });
  }
  if (meta.mcpServers) {
    const count = Object.keys(meta.mcpServers).length;
    if (count > 0) resources.push({ kind: 'mcp', label: t('plugins.resourceLocalMcp'), count });
  }
  if (meta.browserExtensions) {
    const req = meta.browserExtensions.filter(e => e.required).length;
    if (req > 0) resources.push({ kind: 'automation', label: t('plugins.resourceLocalPerms'), count: req });
  }

  return resources;
}
