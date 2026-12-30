import type { Language } from '../i18n'

export function projectCopy(language: Language) {
  return {
    fr: { intro: 'Regroupez vos conversations et donnez à Bob des instructions propres à chaque projet.', local: 'Enregistré sur ce téléphone', empty: 'Commencez une conversation dans ce projet.', back: 'Tous les projets', removeConfirm: 'Supprimer ce projet ? Ses conversations seront conservées dans l’historique, sans projet.', instructions: 'Ces instructions s’appliquent à chaque nouvelle réponse dans ce projet. Les autres conversations du projet ne sont pas partagées automatiquement.', busy: 'Attendez la fin de la réponse pour modifier les projets.' },
    en: { intro: 'Group your conversations and give Bob instructions for each project.', local: 'Saved on this phone', empty: 'Start a conversation in this project.', back: 'All projects', removeConfirm: 'Delete this project? Its conversations will remain in history without a project.', instructions: 'These instructions apply to each new reply in this project. Other conversations in the project are not shared automatically.', busy: 'Wait for the reply to finish before editing projects.' },
    es: { intro: 'Agrupa tus conversaciones y dale a Bob instrucciones para cada proyecto.', local: 'Guardado en este teléfono', empty: 'Inicia una conversación en este proyecto.', back: 'Todos los proyectos', removeConfirm: '¿Eliminar este proyecto? Sus conversaciones se conservarán en el historial, sin proyecto.', instructions: 'Estas instrucciones se aplican a cada nueva respuesta en este proyecto. Las demás conversaciones del proyecto no se comparten automáticamente.', busy: 'Espera a que termine la respuesta para editar los proyectos.' },
  }[language]
}
