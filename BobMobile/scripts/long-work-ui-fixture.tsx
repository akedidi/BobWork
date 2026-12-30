/** Dedicated test entry; never imported by the production application. */
import { registerRootComponent } from 'expo'
import * as SecureStore from 'expo-secure-store'
import * as FileSystem from 'expo-file-system/legacy'
import React,{useEffect,useState} from 'react'
import { View,ActivityIndicator } from 'react-native'
import App from '../App'
import { desktopStore } from '../src/remote/device'
import { saveMobileConfig,MOBILE_LANGUAGE_KEY,MOBILE_MODE_KEY } from '../src/mobileAgent/device'
import { DEFAULT_CONFIG } from '../src/mobileAgent/client'
function Fixture(){const[ready,setReady]=useState(false);useEffect(()=>{void(async()=>{
 const marker=`${FileSystem.documentDirectory}p5-work-fixture-initialized`
 if(!(await FileSystem.getInfoAsync(marker)).exists){
  await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY,'fr');await SecureStore.setItemAsync(MOBILE_MODE_KEY,'mobile')
  await saveMobileConfig({...DEFAULT_CONFIG,apiKey:'native-ui-test-key'})
  await desktopStore.load();await desktopStore.save({serverUrl:'http://127.0.0.1:8120',accessToken:'long-work-ui-token'},'Mac de recette P5')
  await FileSystem.writeAsStringAsync(marker,'fixture-only')
 }
 setReady(true)
})()},[]);return ready?<App/>:<View><ActivityIndicator/></View>}
registerRootComponent(Fixture)
