import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, expect, it, vi } from 'vitest'
const mocks=vi.hoisted(()=>({get:vi.fn(),save:vi.fn(),enable:vi.fn(),pair:vi.fn(),disconnect:vi.fn(),open:vi.fn(),logo:vi.fn()}))
vi.mock('@tauri-apps/api/event',()=>({listen:vi.fn().mockResolvedValue(()=>{})}))
vi.mock('@tauri-apps/plugin-opener',()=>({openUrl:mocks.open}))
vi.mock('../../lib/ipc',()=>({getTelegramRemoteStatus:mocks.get,saveTelegramRemoteToken:mocks.save,setTelegramRemoteEnabled:mocks.enable,createTelegramRemotePairing:mocks.pair,disconnectTelegramRemote:mocks.disconnect,setTelegramRemoteLogo:mocks.logo}))
vi.mock('./SettingsShared',()=>({Card:({title,children}:any)=><section><h2>{title}</h2>{children}</section>,ToggleRow:({title,value,disabled,onChange}:any)=><input aria-label={title} type="checkbox" checked={value} disabled={disabled} onChange={e=>onChange(e.target.checked)}/>}))
import TelegramRemoteCard from './TelegramRemoteCard'
const initial={enabled:false,tokenConfigured:false,state:'disabled'}
beforeEach(()=>{vi.clearAllMocks();mocks.get.mockResolvedValue(initial);mocks.open.mockResolvedValue(undefined)})
it('keeps access disabled without credentials and clears a successfully saved token',async()=>{
  mocks.save.mockResolvedValue({...initial,tokenConfigured:true,botUsername:'test_bot'})
  render(<TelegramRemoteCard t={key=>key}/>);await waitFor(()=>expect(mocks.get).toHaveBeenCalled())
  expect(screen.getByLabelText('settings.telegramEnable')).toBeDisabled()
  const input=screen.getByLabelText('settings.telegramToken');fireEvent.change(input,{target:{value:'dummy-private-token'}});fireEvent.click(screen.getByText('settings.telegramSave'))
  await waitFor(()=>expect(input).toHaveValue(''));expect(mocks.save).toHaveBeenCalledWith('dummy-private-token');expect(screen.queryByText('dummy-private-token')).not.toBeInTheDocument()
})
it('pairs through an expiring command and disconnects the actual paired account',async()=>{
  mocks.get.mockResolvedValue({...initial,enabled:true,tokenConfigured:true})
  mocks.pair.mockResolvedValue({code:'single-use-code',url:'https://t.me/test_bot?start=single-use-code',expiresInSeconds:300})
  const {unmount}=render(<TelegramRemoteCard t={key=>key}/>);fireEvent.click(await screen.findByText('settings.telegramPair'))
  expect(await screen.findByText('/start single-use-code')).toBeInTheDocument();fireEvent.click(screen.getByText('settings.telegramOpen'));expect(mocks.open).toHaveBeenCalledWith('https://t.me/test_bot?start=single-use-code');unmount()
  mocks.get.mockResolvedValue({...initial,enabled:true,tokenConfigured:true,pairedUser:'Owner'})
  mocks.disconnect.mockResolvedValue({...initial,enabled:true,tokenConfigured:true})
  render(<TelegramRemoteCard t={key=>key}/>);fireEvent.click(await screen.findByText('settings.telegramDisconnect'));await waitFor(()=>expect(mocks.disconnect).toHaveBeenCalled());expect(await screen.findByText('settings.telegramPair')).toBeInTheDocument()
})
it('shows a failed activation without claiming that Telegram is active',async()=>{
  mocks.get.mockResolvedValue({...initial,tokenConfigured:true});mocks.enable.mockRejectedValue(new Error('connection refused'))
  render(<TelegramRemoteCard t={key=>key}/>);const toggle=screen.getByLabelText('settings.telegramEnable');await waitFor(()=>expect(toggle).not.toBeDisabled());fireEvent.click(toggle);expect(await screen.findByRole('alert')).toHaveTextContent('connection refused');expect(toggle).not.toBeChecked()
})
