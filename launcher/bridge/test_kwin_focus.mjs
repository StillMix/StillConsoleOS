import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { runInNewContext } from 'node:vm'
import test from 'node:test'
const source = await readFile(new URL('kwin_focus.js', import.meta.url), 'utf8')
function fixture() {
  const console = {internalId:'own-window',pid:42,resourceClass:'org.mozilla.firefox',caption:'StillConsole OS — Mozilla Firefox'}
  const steam = {internalId:'steam-window',pid:73,resourceClass:'steam',caption:'Install'}
  let active=console, changes=0
  const workspace={windowList:()=>[console,steam],get activeWindow(){return active},set activeWindow(value){changes++;active=value}}
  const call=request=>runInNewContext(source+'\nstillConsoleFocus('+JSON.stringify(request)+')',{workspace})
  return {console,steam,call,setActive:value=>{active=value},changes:()=>changes,active:()=>active}
}
test('capture identifies only the active StillConsole browser',()=>{
  const vm=fixture()
  const captured=vm.call({op:'capture'})
  assert.equal(captured.target.id,'own-window')
  vm.setActive(vm.steam)
  assert.equal(vm.call({op:'capture'}).ok,false)
  assert.equal(vm.changes(),0)
})
test('restore activates exactly the captured window, without window rules',()=>{
  const vm=fixture(), target=vm.call({op:'capture'}).target
  vm.setActive(vm.steam)
  assert.equal(vm.call({op:'restore',target}).restored,true)
  assert.equal(vm.active(),vm.console)
  assert.equal(vm.changes(),1)
  assert.equal(vm.console.keepAbove,undefined)
})
for(const change of [win=>{win.caption='Other tab'},win=>{win.pid=99},win=>{win.resourceClass='steam'},win=>{win.internalId='replacement'},win=>{win.modal=true}]) {
  test(`changed window is never activated: ${change}`,()=>{
    const vm=fixture(),target=vm.call({op:'capture'}).target
    vm.setActive(vm.steam);change(vm.console)
    assert.equal(vm.call({op:'restore',target}).restored,false)
    assert.equal(vm.changes(),0)
  })
}
test('user-selected foreign app is left active',()=>{
  const vm=fixture(),target=vm.call({op:'capture'}).target
  vm.setActive({resourceClass:'dolphin'})
  assert.equal(vm.call({op:'restore',target}).restored,false)
  assert.equal(vm.changes(),0)
})
test('real game exit can return to the captured console, but never over a Steam modal',()=>{
  const vm=fixture(),target=vm.call({op:'capture'}).target
  vm.setActive({resourceClass:'game-window'})
  assert.equal(vm.call({op:'return',target}).restored,true)
  vm.steam.modal=true;vm.setActive(vm.steam)
  assert.equal(vm.call({op:'return',target}).reason,'steam_dialog')
  assert.equal(vm.call({op:'restore',target}).reason,'steam_dialog')
})
