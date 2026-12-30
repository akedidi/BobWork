

import { useT } from '../../i18n'
import ModesView from '../ModesView'
import { Heading } from './SettingsShared'
import { releaseInferenceSources, releaseSupportsAgent } from '../../lib/releaseAgentSupport'
import { AGNO_MODE_CARDS } from '../../lib/agnoModes'

export default function ModesSettingsTab(_props: any) {
  const t = useT()
  const bobSupported = releaseSupportsAgent('bob')
  const inferenceSources = releaseInferenceSources()

  return (
    <>
      <Heading title={t('settings.tabModes')} description={t('settings.modesDesc')} />

      {bobSupported && <section className="mode-family-section" aria-labelledby="bob-mode-family-title">
        <div className="mode-family-heading">
          <div>
            <h2 id="bob-mode-family-title">{t('modes.bobTitle')}</h2>
            <p>{t('modes.bobDescription')}</p>
          </div>
          <span className="mode-family-runtime">IBM Bob Shell</span>
        </div>
        <ModesView embedded />
      </section>}

      {inferenceSources.length > 0 && <section className="mode-family-section" aria-labelledby="agno-mode-family-title">
        <div className="mode-family-heading">
          <div>
            <h2 id="agno-mode-family-title">{t('modes.agnoTitle')}</h2>
            <p>{t('modes.agnoDescription')}</p>
          </div>
          <span className="mode-family-runtime">{inferenceSources.map(source => source === 'custom' ? 'API' : source === 'ollama' ? 'Ollama' : 'ICA').join(' · ')}</span>
        </div>
        <div className="modes-grid">
          {AGNO_MODE_CARDS.map(mode => (
            <div className="mode-card" key={mode.slug}>
              <div className="mode-card-main">
                <strong>{t(`modes.agno_${mode.slug}`)}</strong>
                <p>{t(`modes.agno_${mode.slug}Desc`)}</p>
                <div className="mode-card-meta">
                  <span className="skill-builtin-badge">Agno</span>
                  {mode.groups.map(group => (
                    <span key={group} className="mode-group-chip">{group}</span>
                  ))}
                </div>
              </div>
            </div>
          ))}
        </div>
      </section>}
    </>
  )
}
