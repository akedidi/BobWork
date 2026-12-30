import { Ionicons } from '@expo/vector-icons'
import { fetch as expoFetch } from 'expo/fetch'
import React, { useContext, useEffect, useImperativeHandle, useMemo, useRef, useState } from 'react'
import { ActivityIndicator, Alert, Linking, Keyboard, KeyboardAvoidingView, Platform, Pressable, ScrollView, StyleSheet, Switch, Text, TextInput, View } from 'react-native'
import { formatDate, type Language } from '../i18n'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import { integrationCopy, isIntegration, neonEndpoint, type IntegrationTemplate } from '../mobileAgent/integrationCatalog'
import { integrationUxCopy } from '../mobileAgent/integrationUxCopy'
import { databaseDraft, canUseSavedConnectionAccess, categoryTemplates, connectionDraft, connectionHost, connectionState, connectionTab, connectionTemplate, connectionTest, parameterFields, persistConnection, removeConnection, validatedConnection, type DatabaseTemplate, type HeaderField, type IntegrationTab, type ParameterField, type ParameterType } from '../mobileAgent/integrationPresentation'
import type { MobileExtension } from '../mobileAgent/extensions'
import { testMobileConnector } from '../mobileAgent/extensionTransport'
import { readExtensionSecret, saveExtensions, writeExtensionSecret } from '../mobileAgent/extensionStore'
import { MobileServicesContext } from '../mobileAgent/MobileServices'
import { newId } from '../mobileAgent/types'

type Phase = 'testing' | 'saving' | null
type Route = { template: IntegrationTemplate; item?: MobileExtension } | null
type Icon = React.ComponentProps<typeof Ionicons>['name']
const templateIcons: Record<IntegrationTemplate, Icon> = { rest: 'code-slash-outline', graphql: 'git-branch-outline', webhook: 'flash-outline', github: 'logo-github', notion: 'document-text-outline', supabase: 'server-outline', postgrest: 'server-outline', neon: 'server-outline', turso: 'layers-outline', mcp: 'git-network-outline' }
const titleFor = (template: IntegrationTemplate, language: Language) => template === 'github' ? 'GitHub' : template === 'notion' ? 'Notion' : integrationCopy(language).kinds[template]
const storage = { readSecret: readExtensionSecret, writeSecret: writeExtensionSecret, save: saveExtensions }

export function MobileIntegrationsScreen({ visible, language, items, onChange, onClose, ref }: { ref?: React.Ref<{ back: () => void }>; visible: boolean; language: Language; items: MobileExtension[]; onChange: (items: MobileExtension[]) => void; onClose: () => void }) {
  const { colors } = useTheme(), styles = useThemedStyles(themedStyles)
  const copy = integrationUxCopy(language), catalog = integrationCopy(language), services = useContext(MobileServicesContext)
  const [tab, setTab] = useState<IntegrationTab>('catalog'), [route, setRoute] = useState<Route>(null)
  const [phase, setPhase] = useState<Phase>(null), [testingId, setTestingId] = useState<string | null>(null)
  const [dbFormRevision, setDbFormRevision] = useState(0)
  const content = useRef<ScrollView>(null)
  const operation = useRef<AbortController | null>(null), latest = useRef(items)
  latest.current = items
  const connections = useMemo(() => items.filter(isIntegration), [items])
  useEffect(() => { if (!visible) { operation.current?.abort(); setRoute(null); setPhase(null); setTestingId(null) } }, [visible])
  useEffect(() => () => operation.current?.abort(), [])
  const changed = (next: MobileExtension[]) => { latest.current = next; onChange(next) }
  const open = (template: IntegrationTemplate, item?: MobileExtension) => setRoute({ template, item })
  const back = () => { if (phase === 'saving') return; operation.current?.abort(); if (route) setRoute(null); else onClose() }
  async function toggle(item: MobileExtension, enabled: boolean) {
    if (phase) return
    setPhase('saving')
    try { const next = latest.current.map(value => value.id === item.id ? { ...value, enabled } : value); await saveExtensions(next); changed(next) }
    catch { Alert.alert(catalog.title, copy.storageError) } finally { setPhase(null) }
  }
  async function testSaved(item: MobileExtension) {
    if (phase || operation.current) return
    const controller = new AbortController(); operation.current = controller; setPhase('testing'); setTestingId(item.id)
    const timer = setTimeout(() => controller.abort(), 25000)
    let lastTest: MobileExtension['lastTest']
    try { lastTest = connectionTest(await testMobileConnector(item, readExtensionSecret, services.connectorFetch ?? expoFetch as unknown as typeof fetch, controller.signal)) }
    catch { if (!controller.signal.aborted) lastTest = { state: 'failed', checkedAt: new Date().toISOString() } }
    try { if (lastTest && !controller.signal.aborted) { setPhase('saving'); const next = latest.current.map(value => value.id === item.id ? { ...value, lastTest } : value); await saveExtensions(next); changed(next) } }
    catch { Alert.alert(catalog.title, copy.storageError) }
    finally { clearTimeout(timer); if (operation.current === controller) operation.current = null; setTestingId(null); setPhase(null) }
  }
  useImperativeHandle(ref, () => ({ back }))
  if (!visible) return null
  const list = tab === 'catalog' ? connections : connections.filter(item => connectionTab(item) === tab)
  const groups = tab === 'catalog' ? [
    { id: 'services', title: copy.services, templates: ['github', 'notion'] as IntegrationTemplate[] },
    { id: 'apis', title: copy.apis, templates: ['rest', 'graphql', 'webhook'] as IntegrationTemplate[] },
    { id: 'db', title: '', templates: [] as IntegrationTemplate[] },
    { id: 'mcp', title: copy.mcp, templates: categoryTemplates.mcp },
  ] : [{ id: tab, title: '', templates: categoryTemplates[tab] }]
  const header = route ? (route.item?.name ?? `${copy.connect} ${titleFor(route.template, language)}`) : catalog.title
  return <KeyboardAvoidingView testID="integrations-screen" style={styles.flex} behavior={Platform.OS === 'ios' ? 'padding' : undefined}>
    <View style={styles.header}>
      <Pressable testID="integrations-back" accessibilityRole="button" accessibilityLabel={route ? copy.cancel : copy.close} disabled={phase === 'saving'} onPress={back} style={styles.iconButton}><Ionicons name={route ? 'chevron-back' : 'close'} color={colors.text} size={25} /></Pressable>
      <Text style={styles.title} numberOfLines={2}>{header}</Text><View style={styles.iconButton} />
    </View>
    {route ? <ConnectionEditor key={route.item?.id ?? route.template} template={route.template} previous={route.item} language={language} items={latest} operation={operation} onPhase={setPhase} onSaved={() => setRoute(null)} onChange={changed} onDeleted={() => setRoute(null)} /> : <>
      <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={styles.tabs} style={styles.tabBar}>{(['catalog', 'apis', 'mcp', 'db'] as const).map(value => <Pressable testID={`integrations-tab-${value}`} accessibilityRole="tab" accessibilityLabel={value === 'db' ? `${copy.db} · ${copy.dbFull}` : copy[value]} accessibilityState={{ selected: value === tab }} key={value} disabled={!!phase} onPress={() => setTab(value)} style={[styles.tab, tab === value && styles.tabSelected]}><Text style={[styles.tabText, tab === value && styles.tabTextSelected]}>{copy[value]}</Text>{value !== 'catalog' && connections.some(item => connectionTab(item) === value) && <Text style={styles.tabCount}>{connections.filter(item => connectionTab(item) === value).length}</Text>}</Pressable>)}</ScrollView>
      <ScrollView ref={content} key={tab} testID="integrations-content" keyboardShouldPersistTaps="handled" contentContainerStyle={styles.content}>
        {list.length > 0 && <>
          <Text style={styles.sectionTitle}>{copy.connections}</Text>
          {list.map(item => <View testID={`integration-connection-${item.id}`} style={styles.connectionCard} key={item.id}><Pressable testID={`integration-edit-${item.id}`} accessibilityRole="button" accessibilityLabel={`${copy.manage} ${item.name}`} style={styles.connectionHeader} disabled={!!phase} onPress={() => open(connectionTemplate(item), item)}><TemplateIcon template={connectionTemplate(item)} /><View style={styles.flex}><Text style={styles.cardTitle} numberOfLines={1}>{item.name}</Text><Text style={styles.description} numberOfLines={1}>{connectionHost(item)}</Text></View><Ionicons name="chevron-forward" color={colors.textMuted} size={18} /></Pressable>
            <View style={styles.connectionStatus}><ConnectionBadge item={item} language={language} />{item.lastTest && <Text style={styles.date}>{formatDate(item.lastTest.checkedAt, language)}</Text>}</View>
            <View style={styles.connectionActions}><View style={styles.switchRow}><Switch testID={`integration-toggle-${item.id}`} accessibilityLabel={`${copy.enabled} · ${item.name}`} value={item.enabled} disabled={!!phase} onValueChange={value => void toggle(item, value)} trackColor={{ false: colors.border, true: colors.accent }} /><Text style={styles.description}>{copy.enabled}</Text></View><Pressable testID={`integration-test-${item.id}`} accessibilityRole="button" disabled={!!phase} style={styles.testButton} onPress={() => void testSaved(item)}>{testingId === item.id ? <ActivityIndicator size="small" color={colors.text} /> : <Ionicons name="pulse-outline" color={colors.text} size={17} />}<Text style={styles.smallAction}>{copy.test}</Text></Pressable></View>
          </View>)}<Text style={styles.catalogNote}>{copy.useHint}</Text>
        </>}
        <Text style={styles.sectionTitle}>{tab === 'db' ? copy.dbNew : list.length ? copy.addConnection : copy.chooseService}</Text>
        {tab === 'db' ? <ConnectionEditor key={`db-new-${dbFormRevision}`} template="supabase" inline language={language} items={latest} operation={operation} onPhase={setPhase} onSaved={() => { setDbFormRevision(value => value + 1); content.current?.scrollTo({ y: 0, animated: true }) }} onChange={changed} onDeleted={() => {}} /> : groups.map(group => <View key={group.id} style={styles.providerGroup}>
          {group.id === 'db' && <Pressable testID="integration-connect-db" accessibilityRole="button" accessibilityLabel={copy.dbConfigure} style={styles.providerRow} disabled={!!phase} onPress={() => setTab('db')}><TemplateIcon template="supabase" /><View style={styles.flex}><Text style={styles.cardTitle}>{copy.db}</Text><Text style={styles.description}>{copy.dbConfigure}</Text></View><Ionicons name="chevron-forward" size={18} color={colors.textMuted} /></Pressable>}
          {group.title ? <Text style={styles.groupTitle}>{group.title}</Text> : null}
          {group.templates.map(template => <Pressable testID={`integration-connect-${template}`} accessibilityRole="button" accessibilityLabel={`${copy.connect} ${titleFor(template, language)}`} key={template} style={styles.providerRow} disabled={!!phase} onPress={() => open(template)}><TemplateIcon template={template} /><View style={styles.flex}><Text style={styles.cardTitle}>{titleFor(template, language)}</Text><Text style={styles.description} numberOfLines={2}>{catalog.descriptions[template]}</Text></View><Ionicons name="chevron-forward" size={18} color={colors.textMuted} /></Pressable>)}
        </View>)}
      </ScrollView>
    </>}
  </KeyboardAvoidingView>
}

function TemplateIcon({ template }: { template: IntegrationTemplate }) { const { colors } = useTheme(), styles = useThemedStyles(themedStyles); return <View style={styles.templateIcon}><Ionicons name={templateIcons[template]} color={colors.accent} size={25} /></View> }
function ConnectionBadge({ item, language }: { item: MobileExtension; language: Language }) {
  const { colors } = useTheme(), styles = useThemedStyles(themedStyles), copy = integrationUxCopy(language), state = connectionState(item)
  const color = state === 'verified' ? colors.success : state === 'failed' ? colors.danger : colors.textMuted
  return <View style={styles.badge}><Ionicons name={state === 'verified' ? 'checkmark-circle' : state === 'failed' ? 'alert-circle-outline' : 'ellipse-outline'} color={color} size={14} /><Text style={[styles.badgeText, { color }]}>{copy[state]}</Text></View>
}

function ConnectionEditor({ template: initialTemplate, inline = false, previous, language, items, operation, onPhase, onChange, onSaved, onDeleted }: {
  template: IntegrationTemplate; inline?: boolean; previous?: MobileExtension; language: Language; items: React.RefObject<MobileExtension[]>; operation: React.MutableRefObject<AbortController | null>; onPhase: (phase: Phase) => void; onChange: (items: MobileExtension[]) => void; onSaved: (item: MobileExtension) => void; onDeleted: () => void
}) {
  const { colors, commonStyles } = useTheme(), styles = useThemedStyles(themedStyles), services = useContext(MobileServicesContext)
  const copy = integrationUxCopy(language), catalog = integrationCopy(language)
  const [template, setTemplate] = useState(initialTemplate), [dbPickerOpen, setDbPickerOpen] = useState(false)
  const databaseDrafts = useRef<Partial<Record<DatabaseTemplate, { draft: MobileExtension; secret: string; headers: HeaderField[]; automaticAuth: boolean }>>>({})
  const [draft, setDraft] = useState(() => connectionDraft(template, newId(), language, previous)), [secret, setSecret] = useState('')
  const [params, setParams] = useState<ParameterField[]>(() => parameterFields(previous?.parameters ?? connectionDraft(template, 'preview', language).parameters))
  const [headers, setHeaders] = useState<HeaderField[]>(() => Object.entries(draft.headers ?? {}).map(([name, value]) => ({ name, value })))
  const [advanced, setAdvanced] = useState(false), [phase, setPhase] = useState<Phase>(null), [error, setError] = useState(''), [testFailed, setTestFailed] = useState(false)
  const lock = useRef(false), alive = useRef(true)
  useEffect(() => { alive.current = true; return () => { alive.current = false; operation.current?.abort() } }, [operation])
  const service = template === 'github' || template === 'notion'
  const optionalCredential = !service && (!draft.database || draft.database === 'postgrest')
  const [automaticAuth, setAutomaticAuth] = useState(() => optionalCredential && draft.auth === 'none')
  const savedAccess = canUseSavedConnectionAccess(draft, previous)
  function selectDatabase(next: DatabaseTemplate) {
    if (!draft.database || phase) return
    databaseDrafts.current[draft.database] = { draft, secret, headers, automaticAuth }
    const cached = databaseDrafts.current[next], nextDraft = cached?.draft ?? databaseDraft(draft, next, language)
    setTemplate(next); setDraft(nextDraft); setSecret(cached?.secret ?? '')
    setHeaders(cached?.headers ?? Object.entries(nextDraft.headers ?? {}).map(([name, value]) => ({ name, value })))
    setParams(parameterFields(nextDraft.parameters)); setAutomaticAuth(cached?.automaticAuth ?? (next === 'postgrest' && nextDraft.auth === 'none'))
    setDbPickerOpen(false); setError(''); setTestFailed(false)
  }
  const changePhase = (value: Phase) => { if (alive.current) setPhase(value); onPhase(value) }
  const invalidate = () => { setDraft(value => ({ ...value, lastTest: undefined })); setError(''); setTestFailed(false) }
  const patch = (value: Partial<MobileExtension>, affectsConnection = true) => { setDraft(current => ({ ...current, ...value, ...(affectsConnection ? { lastTest: undefined } : {}) })); setError(''); setTestFailed(false) }
  const field = (label: string, value: string, change: (value: string) => void, id: string, secure = false, hint?: string, url = false) => <View style={styles.field}><Text style={styles.label}>{label}</Text><TextInput testID={id} accessibilityLabel={label} editable={!phase} style={commonStyles.input} value={value} onChangeText={change} autoCapitalize="none" autoCorrect={false} secureTextEntry={secure} autoComplete="off" textContentType="none" importantForAutofill="no" keyboardType={url ? 'url' : 'default'} placeholderTextColor={colors.textMuted} />{hint && <Text style={styles.fieldHint}>{hint}</Text>}</View>
  async function prepare() {
    if (!draft.name.trim()) throw new Error('missingName')
    let item: MobileExtension
    try { item = validatedConnection(draft, params, headers) }
    catch (e) {
      const message = e instanceof Error ? e.message : ''
      throw new Error(message === 'parameter-names' ? 'invalidParams' : message.includes('header') ? 'invalidHeaders' : message.includes('https') || message.includes('endpoint') || message.includes('URL') ? 'invalidUrl' : 'invalidFields')
    }
    if (item.auth && item.auth !== 'none' && !secret && !(savedAccess && await readExtensionSecret(item.id))) throw new Error('missingKey')
    return item
  }
  async function perform(action: 'connect' | 'save' | 'test' | 'unverified') {
    if (lock.current) return
    lock.current = true; setError(''); setTestFailed(false)
    const controller = new AbortController(); operation.current = controller
    let timer: ReturnType<typeof setTimeout> | undefined
    try {
      Keyboard.dismiss()
      // Let iOS finish dismissing its secure input before replacing the form.
      await new Promise<void>(resolve => setTimeout(resolve, Platform.OS === 'ios' ? 350 : 0))
      if (controller.signal.aborted || !alive.current) return
      let item = await prepare()
      if (action === 'test' || action === 'connect') {
        changePhase('testing'); timer = setTimeout(() => controller.abort(), 25000)
        try { item = { ...item, lastTest: connectionTest(await testMobileConnector(item, async id => secret || (savedAccess ? readExtensionSecret(id) : null), services.connectorFetch ?? expoFetch as unknown as typeof fetch, controller.signal)) } }
        catch {
          if (controller.signal.aborted) return
          setDraft(current => ({ ...current, lastTest: { state: 'failed', checkedAt: new Date().toISOString() } })); setTestFailed(true); throw new Error('testFailed')
        }
        if (controller.signal.aborted || !alive.current) return
        setDraft(item)
        if (action === 'test') return
      }
      if (controller.signal.aborted || !alive.current) return
      changePhase('saving')
      try { const next = await persistConnection(item, item.auth === 'none' ? '' : secret, items.current, storage); onChange(next); setSecret(''); onSaved(item) }
      catch { throw new Error('storageError') }
    } catch (e) { if (!controller.signal.aborted && alive.current) { const code = e instanceof Error ? e.message : ''; setError(Object.hasOwn(copy, code) ? copy[code as keyof typeof copy] : copy.invalidFields) } }
    finally { if (timer) clearTimeout(timer); if (operation.current === controller) operation.current = null; lock.current = false; changePhase(null) }
  }
  function remove() {
    Alert.alert(copy.delete, copy.deleteConfirm, [{ text: copy.cancel, style: 'cancel' }, { text: copy.delete, style: 'destructive', onPress: () => {
      if (lock.current) return
      lock.current = true; changePhase('saving')
      void (async () => { const next = await removeConnection(draft.id, items.current, storage); onChange(next); onDeleted() })().catch(() => setError(copy.storageError)).finally(() => { lock.current = false; changePhase(null) })
    } }])
  }
  const fields = <>
    {(previous || draft.database) && field(copy.name, draft.name, name => patch({ name }, false), 'integration-name')}
    {draft.database && <View style={styles.field}><Text style={styles.label}>{copy.dbType}</Text>
      <Pressable testID="integration-db-type" accessibilityRole="combobox" accessibilityLabel={copy.dbType} accessibilityValue={{ text: titleFor(template, language) }} accessibilityState={{ expanded: dbPickerOpen, disabled: !!phase }} disabled={!!phase} style={[commonStyles.input, styles.selectControl]} onPress={() => { Keyboard.dismiss(); setDbPickerOpen(value => !value) }}><Text style={styles.selectText}>{titleFor(template, language)}</Text><Ionicons name={dbPickerOpen ? 'chevron-up' : 'chevron-down'} color={colors.textMuted} size={18} /></Pressable>
      {dbPickerOpen && <View testID="integration-db-options" style={styles.selectOptions}>{categoryTemplates.db.map(value => <Pressable key={value} testID={`integration-db-option-${value}`} accessibilityRole="radio" accessibilityLabel={titleFor(value, language)} accessibilityState={{ selected: template === value }} disabled={!!phase} style={[styles.selectOption, template === value && styles.optionSelected]} onPress={() => selectDatabase(value as DatabaseTemplate)}><Text style={styles.selectText}>{titleFor(value, language)}</Text>{template === value && <Ionicons name="checkmark" color={colors.accent} size={18} />}</Pressable>)}</View>}
    </View>}
    {!service && template !== 'neon' && field(copy.url, draft.endpoint ?? '', endpoint => patch({ endpoint }), 'integration-url', false, draft.database === 'supabase' ? 'https://projet.supabase.co' : draft.database === 'turso' ? 'libsql://base-organisation.turso.io' : undefined, true)}
    {field(template === 'github' ? copy.githubToken : template === 'notion' ? copy.notionToken : template === 'neon' ? copy.neonToken : optionalCredential ? copy.optionalToken : copy.token, secret, value => {
      setSecret(value); invalidate()
      if (automaticAuth) patch({ auth: value ? 'bearer' : 'none' })
      if (template === 'neon' && !draft.endpoint) { const endpoint = neonEndpoint(value); if (endpoint) patch({ endpoint }) }
    }, 'integration-secret', true, savedAccess && draft.auth !== 'none' ? copy.keepSecret : undefined)}
    {service && <Pressable testID="integration-token-help" accessibilityRole="link" style={styles.addRow} onPress={() => void Linking.openURL(template === 'github' ? 'https://github.com/settings/tokens' : 'https://www.notion.so/my-integrations').catch(() => setError(copy.testFailed))}><Text style={styles.link}>{copy.getToken}</Text><Ionicons name="open-outline" color={colors.accent} size={17} /></Pressable>}
    {draft.lastTest && <View testID="integration-test-status" style={styles.result}><ConnectionBadge item={{ ...draft, enabled: true }} language={language} />{draft.lastTest.state === 'reachable' && <Text style={styles.description}>{copy.probeHelp}</Text>}</View>}
    {error ? <Text testID="integration-error" accessibilityRole="alert" style={styles.error}>{error}</Text> : null}
    <Pressable testID="integration-advanced" accessibilityRole="button" accessibilityState={{ expanded: advanced }} style={styles.disclosure} onPress={() => setAdvanced(value => !value)}><Text style={styles.disclosureText}>{copy.advanced}</Text><Ionicons name={advanced ? 'chevron-up' : 'chevron-down'} size={18} color={colors.textMuted} /></Pressable>
    {advanced && <View style={styles.advanced}>
      {!previous && !draft.database && field(copy.name, draft.name, name => patch({ name }, false), 'integration-name')}
      {(service || template === 'neon') && field(copy.url, draft.endpoint ?? '', endpoint => patch({ endpoint }), 'integration-url', false, undefined, true)}
      {field(copy.description, draft.description, description => patch({ description }, false), 'integration-description')}
      {optionalCredential && <View style={styles.field}><Text style={styles.label}>{copy.auth}</Text><View style={styles.wrap}>{(['none', 'bearer', 'header'] as const).map(auth => <Pressable testID={`integration-auth-${auth}`} key={auth} accessibilityRole="radio" accessibilityState={{ selected: draft.auth === auth }} disabled={!!phase} style={[styles.option, draft.auth === auth && styles.optionSelected]} onPress={() => { setAutomaticAuth(false); patch({ auth, ...(auth === 'header' ? { headerName: draft.headerName ?? 'X-API-Key' } : {}) }) }}><Text style={styles.optionText}>{auth === 'none' ? copy.none : auth === 'bearer' ? copy.bearer : copy.headerAuth}</Text></Pressable>)}</View>{draft.auth === 'header' && field(copy.headerName, draft.headerName ?? '', headerName => patch({ headerName }), 'integration-key-header')}</View>}
      {template === 'rest' && <View style={styles.field}><Text style={styles.label}>{copy.method}</Text><View style={styles.wrap}>{(['GET', 'POST', 'PUT', 'PATCH', 'DELETE'] as const).map(method => <Pressable key={method} disabled={!!phase} accessibilityRole="radio" accessibilityState={{ selected: method === draft.method }} onPress={() => patch({ method })} style={[styles.option, method === draft.method && styles.optionSelected]}><Text style={styles.optionText}>{method}</Text></Pressable>)}</View></View>}

      {draft.kind === 'api' && !draft.database && <View style={styles.field}><Text style={styles.sectionTitle}>{copy.parameters}</Text>{params.map((param, index) => <View key={index} style={styles.parameter}>
        {field(copy.parameterName, param.name, name => { setParams(values => values.map((value, i) => i === index ? { ...value, name } : value)); invalidate() }, `integration-parameter-${index}`)}
        <View style={styles.wrap}>{(['string', 'number', 'integer', 'boolean', 'object', 'array'] as ParameterType[]).map(type => <Pressable key={type} disabled={!!phase} accessibilityRole="radio" accessibilityState={{ selected: param.definition.type === type }} onPress={() => { setParams(values => values.map((value, i) => i === index ? { ...value, definition: value.definition.type === type ? value.definition : { type, ...(type === 'array' ? { items: {} } : {}) } } : value)); invalidate() }} style={[styles.option, param.definition.type === type && styles.optionSelected]}><Text style={styles.optionText}>{type === 'string' ? copy.text : copy[type]}</Text></Pressable>)}</View>
        <View style={styles.connectionActions}><View style={styles.switchRow}><Switch accessibilityLabel={`${copy.required} ${param.name}`} disabled={!!phase} value={param.required} onValueChange={required => { setParams(values => values.map((value, i) => i === index ? { ...value, required } : value)); invalidate() }} /><Text style={styles.description}>{copy.required}</Text></View><Pressable accessibilityRole="button" accessibilityLabel={`${copy.remove} ${param.name}`} style={styles.iconButton} onPress={() => { setParams(values => values.filter((_, i) => i !== index)); invalidate() }}><Ionicons name="trash-outline" color={colors.danger} size={20} /></Pressable></View>
      </View>)}<Pressable testID="integration-add-parameter" accessibilityRole="button" style={styles.addRow} disabled={!!phase} onPress={() => { setParams(values => [...values, { name: '', definition: { type: 'string' }, required: false }]); invalidate() }}><Ionicons name="add-circle-outline" color={colors.accent} size={20} /><Text style={styles.link}>{copy.addParameter}</Text></Pressable></View>}
      <Text style={styles.sectionTitle}>{copy.headers}</Text>{headers.map((header, index) => <View key={index} style={styles.parameter}>{field(copy.parameterName, header.name, name => { setHeaders(values => values.map((value, i) => i === index ? { ...value, name } : value)); invalidate() }, `integration-header-name-${index}`)}{field(copy.value, header.value, value => { setHeaders(values => values.map((header, i) => i === index ? { ...header, value } : header)); invalidate() }, `integration-header-value-${index}`)}<Pressable accessibilityRole="button" style={styles.addRow} onPress={() => { setHeaders(values => values.filter((_, i) => i !== index)); invalidate() }}><Text style={styles.error}>{copy.remove}</Text></Pressable></View>)}
      <Pressable testID="integration-add-header" accessibilityRole="button" style={styles.addRow} disabled={!!phase} onPress={() => { setHeaders(values => [...values, { name: '', value: '' }]); invalidate() }}><Ionicons name="add-circle-outline" color={colors.accent} size={20} /><Text style={styles.link}>{copy.addHeader}</Text></Pressable>
    </View>}
    {previous && <Pressable testID="integration-delete" accessibilityRole="button" disabled={!!phase} style={styles.deleteButton} onPress={remove}><Ionicons name="trash-outline" color={colors.danger} size={18} /><Text style={styles.error}>{copy.delete}</Text></Pressable>}
  </>
  return <View testID="integration-editor" style={inline ? styles.inlineEditor : styles.flex}>
  {inline ? <View testID="integration-form" style={styles.inlineForm}>{fields}</View> : <ScrollView testID="integration-form" contentContainerStyle={styles.form} keyboardShouldPersistTaps="handled">{fields}</ScrollView>}
  <View style={[styles.footer, inline && styles.inlineFooter]}>{previous && <Pressable testID="integration-test" accessibilityRole="button" disabled={!!phase} style={styles.secondaryButton} onPress={() => void perform('test')}>{phase === 'testing' ? <ActivityIndicator color={colors.text} /> : <><Ionicons name="pulse-outline" size={20} color={colors.text} /><Text style={styles.smallAction}>{copy.test}</Text></>}</Pressable>}<Pressable testID="integration-save" accessibilityRole="button" disabled={!!phase} style={[commonStyles.primaryButton, styles.primary, phase && styles.disabled]} onPress={() => void perform(previous ? 'save' : 'connect')}>{phase ? <ActivityIndicator color={colors.buttonText} /> : <Text style={commonStyles.primaryButtonText}>{previous ? copy.save : copy.connect}</Text>}</Pressable></View>
  {testFailed && !phase && <Pressable testID="integration-save-unverified" accessibilityRole="button" style={styles.unverified} onPress={() => void perform('unverified')}><Text style={styles.description}>{copy.saveWithoutTest}</Text></Pressable>}
  </View>
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  inlineEditor: { width: '100%' }, inlineForm: { gap: 18 }, inlineFooter: { paddingHorizontal: 0, paddingBottom: 0, borderTopWidth: 0 }, selectControl: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 10, minHeight: 48 }, selectText: { color: colors.text, fontSize: 15, flexShrink: 1 }, selectOptions: { borderWidth: 1, borderColor: colors.border, backgroundColor: colors.surface, padding: 5, borderRadius: 12, gap: 3 }, selectOption: { minHeight: 44, paddingHorizontal: 12, flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', borderRadius: 8, gap: 10 },
  providerGroup: { gap: 8 }, groupTitle: { color: colors.textMuted, fontSize: 13, fontWeight: '600', marginTop: 8, marginBottom: 2 }, providerRow: { minHeight: 72, flexDirection: 'row', alignItems: 'center', gap: 12, padding: 13, borderRadius: 15, backgroundColor: colors.surface },
  flex: { flex: 1, minWidth: 0 }, header: { minHeight: 66, flexDirection: 'row', alignItems: 'center', paddingHorizontal: 10, gap: 8, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: colors.border }, title: { flex: 1, color: colors.text, fontWeight: '700', fontSize: 21, paddingVertical: 8 }, iconButton: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }, tabBar: { flexGrow: 0, maxHeight: 76 }, tabs: { flexGrow: 1, paddingHorizontal: 16, paddingVertical: 12, gap: 5 }, tab: { minHeight: 44, flexGrow: 1, paddingHorizontal: 12, borderRadius: 12, alignItems: 'center', justifyContent: 'center', flexDirection: 'row', gap: 5 }, tabSelected: { backgroundColor: colors.surfaceRaised }, tabText: { color: colors.textMuted, fontSize: 13, fontWeight: '500' }, tabTextSelected: { color: colors.text, fontWeight: '700' }, tabCount: { color: colors.textMuted, fontSize: 11 }, content: { padding: 20, paddingBottom: 40, gap: 14 }, hero: { paddingVertical: 12, gap: 8, marginBottom: 8 }, headline: { color: colors.text, fontSize: 27, fontWeight: '700', letterSpacing: -.6 }, intro: { color: colors.textMuted, fontSize: 15, lineHeight: 23 }, catalogNote: { color: colors.textMuted, fontSize: 12, lineHeight: 19, textAlign: 'center', margin: 12 }, templateIcon: { width: 44, height: 44, borderRadius: 13, backgroundColor: colors.accentSoft, alignItems: 'center', justifyContent: 'center' }, serviceCard: { borderRadius: 19, padding: 18, backgroundColor: colors.surface, borderWidth: 1, borderColor: colors.border, gap: 19 }, serviceHeader: { flexDirection: 'row', alignItems: 'center', gap: 13 }, serviceTitle: { color: colors.text, fontSize: 19, fontWeight: '700', marginBottom: 5 }, serviceFooter: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 8 }, connectButton: { backgroundColor: colors.button, borderRadius: 22, paddingHorizontal: 16, minHeight: 44, flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 8 }, connectText: { color: colors.buttonText, fontSize: 13, fontWeight: '700' }, description: { color: colors.textMuted, fontSize: 12, lineHeight: 19 }, badge: { flexDirection: 'row', alignItems: 'center', gap: 5, flexShrink: 1 }, badgeText: { fontSize: 11, fontWeight: '600', flexShrink: 1 }, sectionTitle: { color: colors.text, fontSize: 17, fontWeight: '700' }, choiceCard: { flexDirection: 'row', alignItems: 'center', gap: 12, borderRadius: 16, backgroundColor: colors.surface, padding: 16 }, cardTitle: { color: colors.text, fontSize: 16, fontWeight: '700', marginBottom: 3 }, connectionCard: { borderRadius: 18, borderWidth: 1, borderColor: colors.border, padding: 16, backgroundColor: colors.surface, gap: 14 }, connectionHeader: { flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 48 }, connectionStatus: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 8 }, date: { color: colors.textMuted, fontSize: 10 }, connectionActions: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 8 }, switchRow: { flexDirection: 'row', alignItems: 'center', gap: 8, flexShrink: 1 }, testButton: { minHeight: 44, paddingHorizontal: 12, flexDirection: 'row', alignItems: 'center', gap: 6 }, smallAction: { color: colors.text, fontWeight: '600', fontSize: 13 }, emptyContent: { flexGrow: 1 }, empty: { flex: 1, justifyContent: 'center', alignItems: 'center', paddingHorizontal: 12, paddingBottom: 60, gap: 14 }, emptyIcon: { width: 76, height: 76, borderRadius: 24, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.accentSoft, marginBottom: 4 }, emptyTitle: { color: colors.text, textAlign: 'center', fontSize: 21, fontWeight: '700' }, emptyText: { color: colors.textMuted, fontSize: 14, lineHeight: 21, textAlign: 'center', marginBottom: 7, maxWidth: 290 }, editorHero: { flexDirection: 'row', gap: 12, alignItems: 'center', marginBottom: 5 }, form: { padding: 22, gap: 22, paddingBottom: 30 }, field: { gap: 8 }, label: { color: colors.text, fontSize: 13, fontWeight: '600' }, fieldHint: { color: colors.textMuted, fontSize: 11, lineHeight: 17 }, wrap: { flexDirection: 'row', flexWrap: 'wrap', gap: 7 }, option: { borderWidth: 1, borderColor: colors.border, borderRadius: 11, minHeight: 44, paddingHorizontal: 12, justifyContent: 'center' }, optionSelected: { borderColor: colors.accent, backgroundColor: colors.accentSoft }, optionText: { color: colors.text, fontSize: 12 }, disclosure: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', minHeight: 48, gap: 10 }, disclosureText: { color: colors.textMuted, fontSize: 13, fontWeight: '600' }, advanced: { gap: 20 }, parameter: { padding: 14, gap: 12, borderRadius: 14, borderWidth: 1, borderColor: colors.border }, addRow: { minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 7 }, link: { color: colors.accent, fontSize: 13, fontWeight: '600' }, error: { color: colors.danger, fontSize: 12, lineHeight: 19 }, result: { borderRadius: 12, padding: 13, backgroundColor: colors.surface, gap: 8 }, deleteButton: { paddingVertical: 15, minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 8, marginTop: 5 }, footer: { flexDirection: 'row', padding: 18, paddingTop: 12, gap: 10, borderTopWidth: StyleSheet.hairlineWidth, borderColor: colors.border }, primary: { flex: 1 }, secondaryButton: { minWidth: 100, borderRadius: 24, borderColor: colors.border, borderWidth: 1, alignItems: 'center', justifyContent: 'center', flexDirection: 'row', gap: 6, minHeight: 48 }, disabled: { opacity: .6 }, unverified: { padding: 12, alignItems: 'center' },
})
