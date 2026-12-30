import type { AgentErrorCode } from '../mobileAgent/types.ts'

export const chatErgonomicsCopy = {
  fr: { manualEntry: 'Saisir un identifiant de modèle', catalogue: 'Parcourir les modèles', importing: 'Importation de la pièce jointe…', model: 'Modèle', search: 'Rechercher un modèle', current: 'Modèle actuel', custom: 'Identifiant du modèle', choose: 'Utiliser ce modèle', account: 'Vérifier la connexion', retry: 'Réessayer', empty: 'Aucun modèle ne correspond.', manual: 'Saisissez l’identifiant fourni par votre service IBM.', saved: 'Le modèle sera utilisé pour les prochains messages.', loading: 'Chargement des modèles…', restore: 'Recharger les données locales' },
  en: { manualEntry: 'Enter a model identifier', catalogue: 'Browse models', importing: 'Importing attachment…', model: 'Model', search: 'Search models', current: 'Current model', custom: 'Model identifier', choose: 'Use this model', account: 'Check connection', retry: 'Try again', empty: 'No matching models.', manual: 'Enter the identifier supplied by your IBM service.', saved: 'The model will be used for future messages.', loading: 'Loading models…', restore: 'Reload local data' },
  es: { manualEntry: 'Introducir un identificador de modelo', catalogue: 'Explorar modelos', importing: 'Importando adjunto…', model: 'Modelo', search: 'Buscar un modelo', current: 'Modelo actual', custom: 'Identificador del modelo', choose: 'Usar este modelo', account: 'Comprobar conexión', retry: 'Reintentar', empty: 'Ningún modelo coincide.', manual: 'Introduce el identificador de tu servicio IBM.', saved: 'El modelo se usará en los próximos mensajes.', loading: 'Cargando modelos…', restore: 'Recargar datos locales' },
} as const

/** Recovery never repeats a model call for account, storage or cancelled work. */
export function chatErrorRecovery(code: AgentErrorCode): 'account' | 'model' | 'storage' | 'retry' | 'none' {
  if (['authentication', 'invalid-config', 'profile-unavailable', 'gateway-blocked', 'quota'].includes(code)) return 'account'
  if (['forbidden', 'invalid-request', 'context-limit'].includes(code)) return 'model'
  if (code === 'storage') return 'storage'
  if (['network', 'timeout', 'rate-limit', 'invalid-response', 'output-limit'].includes(code)) return 'retry'
  return 'none'
}

export function headerModelLabel(id: string) { return id.split('/').filter(Boolean).pop() || id }
