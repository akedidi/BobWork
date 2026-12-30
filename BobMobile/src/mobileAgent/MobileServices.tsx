import { createContext } from 'react'
import { mobileClient } from './device'

/** Production defaults; a separate native test entry can supply a controlled server. */
export const MobileServicesContext = createContext<{ createClient: typeof mobileClient; connectorFetch?: typeof fetch }>({ createClient: mobileClient })
