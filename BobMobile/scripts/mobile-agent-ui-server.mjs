import http from 'node:http'

const events = []
const frame = value => `data: ${JSON.stringify(value)}\n\n`
const answer = (response, text) => { response.writeHead(200, { 'Content-Type': 'text/event-stream' }); response.end(frame({ choices: [{ delta: { content: text }, finish_reason: 'stop' }] }) + frame({ choices: [], usage: { prompt_tokens: 30, completion_tokens: 10 } }) + 'data: [DONE]\n\n') }
http.createServer(async (request, response) => {
  if (['/models', '/v1/models'].includes(request.url)) { response.setHeader('Content-Type', 'application/json'); response.end(JSON.stringify({ data: [{ id: 'p1-current' }, { id: 'p1-alternate' }] })); return }
  if (request.url === '/events') { response.setHeader('Content-Type', 'application/json'); response.end(JSON.stringify(events)); return }
  if (request.url === '/admin/v1/profile') { response.setHeader('Content-Type', 'application/json'); response.end(JSON.stringify({ instances: [{ instance_status: 'active', instance_id: 'ui-instance', teams: [{ id: 'ui-team' }] }] })); return }
  if (!['/inference/v1/chat/completions', '/v1/chat/completions', '/chat/completions'].includes(request.url)) { response.statusCode = 404; response.end(); return }
  let text = ''; for await (const chunk of request) text += chunk
  const body = JSON.parse(text), last = body.messages.at(-1)
  if (body.model === 'p1-auth-error') { response.writeHead(401, { 'Content-Type': 'application/json' }); response.end(JSON.stringify({ error: { message: 'Controlled expired session' } })); return }
  events.push({ model: body.model, userAgent: request.headers['user-agent'], roles: body.messages.map(m => m.role), lastRole: last.role })
  const lastUser = body.messages.filter(m => m.role === 'user').at(-1)?.content ?? ''
  const qualityCall = (name, args) => { response.writeHead(200, { 'Content-Type': 'text/event-stream' }); response.end(frame({ choices: [{ delta: { tool_calls: [{ index: 0, id: `quality-${events.length}`, type: 'function', function: { name, arguments: JSON.stringify(args) } }] }, finish_reason: 'tool_calls' }] }) + 'data: [DONE]\n\n') }
  if (String(lastUser) === 'Qualité P3 plan') {
    if (last.role === 'user') qualityCall('update_plan', { plan: [{ step: 'Examiner le document', status: 'completed' }, { step: 'Livrer le document', status: 'pending' }] })
    else answer(response, 'La première étape est terminée. Il reste le document à livrer.')
    return
  }
  if (String(lastUser) === 'Qualité P3 reprise') {
    if (last.role === 'user') qualityCall('write_file', { path: 'qualite-p3.md', content: '# Travail conservé\n' })
    else if (last.role === 'tool') { response.writeHead(200, { 'Content-Type': 'text/event-stream' }); response.end(frame({ choices: [{ delta: { content: 'Réponse partielle P3' } }] })); }
    else answer(response, 'REPRISE_P3_OK : le fichier existant a été conservé sans nouvelle écriture.')
    return
  }
  if (String(lastUser) === 'Qualité P3 mémoire') { answer(response, body.messages.some(m => m.role === 'system' && String(m.content).includes('MEMO_P3_CONFIRME')) ? 'MEMO_P3_PRESENT' : 'MEMO_P3_ABSENT'); return }
  const system = body.messages.filter(m => m.role === 'system').map(m => m.content).join('\n')
  if (system.startsWith('Review code changes')) { const files = JSON.parse(last.content); answer(response, JSON.stringify({ findings: files.length ? [{ path: files[0].path, line: 1, severity: 'info', title: 'Observation de recette', detail: 'Emplacement contrôlé pour vérifier la navigation.' }] : [] })); return }
  if (system.startsWith('Summarize the following conversation data')) { answer(response, String(last.content).includes('Bonjour') ? 'UI_MEMORY: Bonjour initial conserve.' : 'UI_MEMORY: historique conserve.'); return }
  if (system.includes('UI_MEMORY') && String(last.content) === 'Apres condensation') { answer(response, 'CONTEXTE_REPRIS'); return }
  const initRequested = body.messages.some(m => m.role === 'user' && String(m.content).startsWith('Analyze the files in this conversation'))
  if (initRequested) {
    const call = (name, args) => {
      response.writeHead(200, { 'Content-Type': 'text/event-stream' })
      response.end(frame({ choices: [{ delta: { tool_calls: [{ index: 0, id: `init-${events.length}`, type: 'function', function: { name, arguments: JSON.stringify(args) } }] }, finish_reason: 'tool_calls' }] }) + 'data: [DONE]\n\n')
    }
    if (last.role !== 'tool') { call('list_files', { path: '' }); return }
    const result = JSON.parse(last.content)
    const previous = body.messages.filter(m => m.role === 'assistant').at(-1)?.tool_calls?.find(c => c.id === last.tool_call_id)?.function.name
    if (result.error) { answer(response, 'INIT_REFUSE'); return }
    if (previous === 'list_files' && result.files?.some(f => f.name === 'note-mobile.md')) { call('read_file', { path: 'note-mobile.md' }); return }
    if (previous === 'read_file' && String(result.content).includes('Note de validation')) { call('write_file', { path: 'AGENTS.md', content: '# Projet mobile\n\nLe fichier note-mobile.md contient une note de validation.\nLes fichiers restent dans l’espace de cette conversation.\n' }); return }
    answer(response, previous === 'write_file' && result.written ? 'INIT_UI_OK' : 'INIT_SANS_FICHIERS'); return
  }
  if (system.includes('Selected skill: Synthèse professionnelle') && system.includes('Selected plugin: Révision de texte') && String(last.content).includes('@skill:ui-mention-skill') && String(last.content).includes('@plugin:ui-mention-plugin')) { answer(response, 'MENTIONS_OK'); return }
  if (body.messages.some(m => m.role === 'system' && String(m.content).includes('SKILL_UI_ACTIVE'))) { answer(response, 'SKILL_UI_ACTIVE'); return }
  if (last.role === 'tool') {
    const output = JSON.parse(last.content)
    answer(response, output.error ? 'La modification a été refusée. Aucun fichier créé.' : 'La note est prête. Vous pouvez ouvrir le fichier ci-dessus.')
    return
  }
  const prompt = typeof last.content === 'string' ? last.content : ''
  if (/fichier|note/i.test(prompt)) {
    response.writeHead(200, { 'Content-Type': 'text/event-stream' })
    const call = { index: 0, id: `ui-tool-${events.length}`, type: 'function', function: { name: 'write_file', arguments: JSON.stringify({ path: 'note-mobile.md', content: '# Note de validation\n\nDocument créé sur l’iPhone.\n\n- Conversation\n- Historique\n- Fichier local\n' }) } }
    response.end(frame({ choices: [{ delta: { tool_calls: [call] }, finish_reason: 'tool_calls' }] }) + 'data: [DONE]\n\n')
    return
  }
  if (/defilement/i.test(prompt)) {
    response.writeHead(200, { 'Content-Type': 'text/event-stream' }); let count = 0
    const timer = setInterval(() => {
      count++
      response.write(frame({ choices: [{ delta: { content: `\n\nParagraphe ${String(count).padStart(2, '0')} : une réponse détaillée qui continue de grandir pendant la lecture des documents et doit rester lisible dans la conversation mobile.` } }] }))
      if (count >= 36) { clearInterval(timer); response.end(frame({ choices: [{ delta: { content: '\n\nFIN_DE_REPONSE_VISIBLE' }, finish_reason: 'stop' }] }) + 'data: [DONE]\n\n') }
    }, 250)
    response.on('close', () => clearInterval(timer)); return
  }
  if (/longue/i.test(prompt)) {
    response.writeHead(200, { 'Content-Type': 'text/event-stream' }); let count = 0
    const timer = setInterval(() => { response.write(frame({ choices: [{ delta: { content: count++ === 0 ? 'Réponse en cours. ' : 'Suite de la réponse. ' } }] })); if (count > 80) { clearInterval(timer); response.end(frame({ choices: [{ delta: {}, finish_reason: 'stop' }] }) + 'data: [DONE]\n\n') } }, 150)
    response.on('close', () => clearInterval(timer)); return
  }
  answer(response, 'Bonjour, votre espace mobile est prêt. Ceci est une réponse du serveur de validation.')
}).listen(8100, '127.0.0.1', () => console.log('Isolated mobile model fixture listening on port 8100'))
