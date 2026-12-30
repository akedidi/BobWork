import * as FileSystem from 'expo-file-system/legacy'
import * as SecureStore from 'expo-secure-store'
import { DesktopStore } from './desktops'
import { WorkStore } from './work'
import { BobApi } from '../api'
import { newId } from '../mobileAgent/types'
const folder = () => { if (!FileSystem.documentDirectory) throw new Error('desktop-storage'); return `${FileSystem.documentDirectory}bob-mobile-desktops/` }
export const desktopStore = new DesktopStore({
  readSlot: async slot => { const file = `${folder()}desktops-${slot}.json`; return (await FileSystem.getInfoAsync(file)).exists ? FileSystem.readAsStringAsync(file) : null },
  writeSlot: async (slot, value) => { await FileSystem.makeDirectoryAsync(folder(), { intermediates: true }); await FileSystem.writeAsStringAsync(`${folder()}desktops-${slot}.json`, value) },
  readSecret: key => SecureStore.getItemAsync(key), writeSecret: (key, value) => SecureStore.setItemAsync(key, value), deleteSecret: key => SecureStore.deleteItemAsync(key),
})

export const delegatedWork = new WorkStore({
 read: async name => { const file=`${folder()}${name}`; return (await FileSystem.getInfoAsync(file)).exists ? FileSystem.readAsStringAsync(file) : null },
 write: async (name,content) => { await FileSystem.makeDirectoryAsync(folder(),{intermediates:true}); await FileSystem.writeAsStringAsync(`${folder()}${name}`,content) },
}, async id => new BobApi(await desktopStore.get(id)), newId)
