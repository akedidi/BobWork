import type { Language } from '../i18n'
import type { BobSlashCommand } from '../types'

// Same built-ins as BobDesktop/services/bob_slash_commands.rs. Remote sessions
// keep using the catalog advertised by their own desktop, including additions.
export const MOBILE_SLASH_COMMAND_NAMES = ['help', 'init', 'clear', 'copy', 'condense', 'exit', 'resume', 'team', 'manage-secrets', 'mcp', 'mode', 'skills', 'status', 'docs', 'logs', 'bug', 'settings', 'permissions', 'review', 'undo', 'restore', 'login', 'logout', 'hooks', 'version'] as const
export type MobileSlashName = typeof MOBILE_SLASH_COMMAND_NAMES[number]

const descriptions: Record<Language, Record<MobileSlashName, string>> = {
  fr: {
    review: 'Revoir les changements par fichier et ligne', undo: 'Prévisualiser l’annulation du dernier échange', restore: 'Choisir un point de restauration', login: 'Reconnecter le compte IBM mobile', logout: 'Retirer la clé IBM de ce téléphone', hooks: 'Configurer les hooks des connecteurs', version: 'Version et capacités du moteur actif',
    help: 'Voir toutes les commandes', init: 'Analyser les fichiers de cette conversation et préparer AGENTS.md',
    clear: 'Commencer une nouvelle conversation en conservant l’historique', copy: 'Copier la dernière réponse',
    condense: 'Résumer le contexte en conservant les messages à l’écran', exit: 'Choisir un autre espace de travail',
    resume: 'Retrouver une conversation', team: 'Configurer l’équipe IBM', 'manage-secrets': 'Gérer les accès des connecteurs',
    mcp: 'Gérer les connecteurs MCP', mode: 'Changer de mode : agent, ask ou plan', skills: 'Ajouter un skill au prompt',
    status: 'Voir l’état de la conversation et la consommation', docs: 'Consulter la documentation Bob Shell',
    logs: 'Voir le diagnostic mobile ; journaux Shell sur le bureau', bug: 'Préparer un diagnostic à partager',
    settings: 'Ouvrir les réglages', permissions: 'Voir les autorisations du mode mobile',
  },
  en: {
    review: 'Review changes by file and line', undo: 'Preview undoing the latest exchange', restore: 'Choose a restore point', login: 'Reconnect the mobile IBM account', logout: 'Remove the IBM key from this phone', hooks: 'Configure connector hooks', version: 'Active engine version and capabilities',
    help: 'See all commands', init: 'Analyze this conversation’s files and prepare AGENTS.md',
    clear: 'Start a new conversation and keep the history', copy: 'Copy the latest reply',
    condense: 'Summarize context while keeping messages on screen', exit: 'Choose another workspace',
    resume: 'Resume a conversation', team: 'Configure the IBM team', 'manage-secrets': 'Manage connector credentials',
    mcp: 'Manage MCP connectors', mode: 'Switch mode: agent, ask or plan', skills: 'Add a skill to the prompt',
    status: 'See conversation status and usage', docs: 'Read Bob Shell documentation',
    logs: 'See mobile diagnostics; Shell logs are on the desktop', bug: 'Prepare diagnostics to share',
    settings: 'Open settings', permissions: 'See mobile mode permissions',
  },
  es: {
    review: 'Revisar cambios por archivo y línea', undo: 'Ver cómo deshacer el último intercambio', restore: 'Elegir un punto de restauración', login: 'Reconectar la cuenta IBM móvil', logout: 'Retirar la clave IBM de este teléfono', hooks: 'Configurar hooks de conectores', version: 'Versión y capacidades del motor activo',
    help: 'Ver todos los comandos', init: 'Analizar los archivos de esta conversación y preparar AGENTS.md',
    clear: 'Iniciar una conversación y conservar el historial', copy: 'Copiar la última respuesta',
    condense: 'Resumir el contexto conservando los mensajes en pantalla', exit: 'Elegir otro espacio de trabajo',
    resume: 'Retomar una conversación', team: 'Configurar el equipo IBM', 'manage-secrets': 'Gestionar los accesos de los conectores',
    mcp: 'Gestionar los conectores MCP', mode: 'Cambiar de modo: agent, ask o plan', skills: 'Añadir un skill al prompt',
    status: 'Ver el estado y el consumo', docs: 'Consultar la documentación de Bob Shell',
    logs: 'Ver el diagnóstico móvil; los registros Shell están en el escritorio', bug: 'Preparar un diagnóstico para compartir',
    settings: 'Abrir ajustes', permissions: 'Ver los permisos del modo móvil',
  },
}

export function mobileSlashCommands(language: Language): BobSlashCommand[] {
  return MOBILE_SLASH_COMMAND_NAMES.map(name => ({ name, description: descriptions[language][name], source: 'mobile',
    ...(name === 'mcp' ? { altNames: ['integrations'] } : name === 'condense' ? { altNames: ['compact'] } : name === 'exit' ? { altNames: ['quit', 'close'] } : {}),
  }))
}

export function parseMobileSlashCommand(text: string): { name: MobileSlashName | null; requested: string; args: string; valid: boolean } | null {
  // Only a leading command is executed. Paths, URLs and inline /words stay text.
  const match = /^\/([a-z][a-z0-9-]*)(?:\s+([\s\S]*))?$/i.exec(text.trim())
  if (!match) return null
  const requested = match[1]!.toLowerCase()
  const canonical = requested === 'integrations' ? 'mcp' : requested === 'compact' ? 'condense' : requested === 'quit' || requested === 'close' ? 'exit' : requested
  const name = MOBILE_SLASH_COMMAND_NAMES.find(value => value === canonical) ?? null
  const args = match[2]?.trim() ?? ''
  return { name, requested, args, valid: name !== null && (!args || name === 'init' || (name === 'mode' && /^(agent|ask|plan)$/i.test(args))) }
}

export function mobileInitPrompt(extra: string) {
  return ['Analyze the files in this conversation’s private workspace using list_files and read_file. Create a concise AGENTS.md using write_file with only verified project structure, conventions, validation commands evidenced by the files, and remaining questions. Do not invent a repository or commands. If there are no project files, ask the user to import them first. The normal write approval is required. Reply in the user’s language.', extra].filter(Boolean).join('\n\n')
}

const ui = {
  fr: { title: 'Commandes Bob', close: 'Fermer', unknown: 'Commande inconnue. Saisissez /help pour voir les commandes disponibles.', usage: 'Utilisation', condensed: 'Contexte condensé. Les messages et fichiers sont conservés.', noContext: 'Aucun nouveau contexte à condenser.', noReply: 'Aucune réponse à copier.', permissions: 'Bob peut lire les fichiers de cette conversation. Chaque écriture demande votre accord. Les modes Question et Plan sont en lecture seule. Les connecteurs sélectionnés demandent leur autorisation avant un appel externe. Les droits du Mac et des serveurs locaux se règlent sur le bureau distant.', diagnostics: 'Diagnostic mobile', share: 'Partager le diagnostic', desktopLogs: 'Ce diagnostic ne contient ni clé ni contenu des messages. Les journaux de Bob Shell sont disponibles sur le bureau distant.', status: 'État', messages: 'Messages', input: 'Jetons d’entrée', output: 'Jetons de sortie', memory: 'Contexte condensé', idle: 'Prêt', yes: 'Oui', no: 'Non', readOnly: 'Passez en mode Agent pour préparer AGENTS.md.', attachments: 'Ces commandes conservent les pièces jointes du brouillon. Envoyez-les avec un message pour les analyser.' },
  en: { title: 'Bob commands', close: 'Close', unknown: 'Unknown command. Type /help to see available commands.', usage: 'Usage', condensed: 'Context condensed. Messages and files were kept.', noContext: 'No new context to condense.', noReply: 'No reply to copy.', permissions: 'Bob can read this conversation’s files. Every write asks for approval. Ask and Plan are read-only. Selected connectors ask for approval before an external call. Mac and local server permissions are managed on the remote desktop.', diagnostics: 'Mobile diagnostics', share: 'Share diagnostics', desktopLogs: 'These diagnostics contain no key or message content. Bob Shell logs are available on the remote desktop.', status: 'Status', messages: 'Messages', input: 'Input tokens', output: 'Output tokens', memory: 'Condensed context', idle: 'Ready', yes: 'Yes', no: 'No', readOnly: 'Switch to Agent mode to prepare AGENTS.md.', attachments: 'These commands keep draft attachments. Send them with a message to analyze them.' },
  es: { title: 'Comandos de Bob', close: 'Cerrar', unknown: 'Comando desconocido. Escriba /help para ver los comandos disponibles.', usage: 'Uso', condensed: 'Contexto resumido. Se conservaron los mensajes y archivos.', noContext: 'No hay nuevo contexto para resumir.', noReply: 'No hay respuesta para copiar.', permissions: 'Bob puede leer los archivos de esta conversación. Cada escritura requiere su autorización. Pregunta y Plan son de solo lectura. Los conectores seleccionados piden autorización antes de una llamada externa. Los permisos del Mac y de los servidores locales se gestionan en el escritorio remoto.', diagnostics: 'Diagnóstico móvil', share: 'Compartir diagnóstico', desktopLogs: 'Este diagnóstico no contiene claves ni mensajes. Los registros de Bob Shell están en el escritorio remoto.', status: 'Estado', messages: 'Mensajes', input: 'Tokens de entrada', output: 'Tokens de salida', memory: 'Contexto resumido', idle: 'Listo', yes: 'Sí', no: 'No', readOnly: 'Cambie al modo Agent para preparar AGENTS.md.', attachments: 'Estos comandos conservan los adjuntos del borrador. Envíelos con un mensaje para analizarlos.' },
}
export const mobileSlashCopy = (language: Language) => ui[language]
