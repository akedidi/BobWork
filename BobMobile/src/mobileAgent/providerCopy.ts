import type { Language } from '../i18n'
const fr = {
  service: 'Service de modèles', ica: 'IBM ICA', bob: 'IBM Bob', key: 'Clé API ICA',
  direct: 'ICA est appelé directement depuis cet iPhone. Aucun ordinateur ni serveur Bob Work requis.',
  models: 'Choisir un modèle ICA', loading: 'Chargement des modèles…', selected: 'Modèle sélectionné',
  runtime: 'Agent LangGraph exécuté sur ce téléphone',
}
type Copy = { [K in keyof typeof fr]: string }
const en: Copy = {
  service: 'Model service', ica: 'IBM ICA', bob: 'IBM Bob', key: 'ICA API key',
  direct: 'ICA is called directly from this iPhone. No computer or Bob Work server is required.',
  models: 'Choose an ICA model', loading: 'Loading models…', selected: 'Selected model',
  runtime: 'LangGraph agent running on this phone',
}
const es: Copy = {
  service: 'Servicio de modelos', ica: 'IBM ICA', bob: 'IBM Bob', key: 'Clave API ICA',
  direct: 'ICA se llama directamente desde este iPhone. No requiere ordenador ni servidor Bob Work.',
  models: 'Elegir un modelo ICA', loading: 'Cargando modelos…', selected: 'Modelo seleccionado',
  runtime: 'Agente LangGraph ejecutado en este teléfono',
}
export const providerCopy = (language: Language): Copy => ({ fr, en, es })[language]
