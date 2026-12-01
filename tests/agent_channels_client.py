import asyncio,aiohttp
class Lane:
 def __init__(self,ws):self.ws=ws;self.pending={};self.events=asyncio.Queue();self.id=0;self.reader=asyncio.create_task(self.read())
 async def read(self):
  try:
   async for m in self.ws:
    if m.type==aiohttp.WSMsgType.TEXT:
     v=m.json()
     if v.get('event'):await self.events.put(v)
     elif v.get('id') in self.pending:
      f=self.pending.pop(v['id'])
      if not f.done():f.set_result(v)
  finally:
   for f in self.pending.values():
    if not f.done():f.set_exception(ConnectionError('channel closed'))
   self.pending.clear()
 async def call(self,op,body):
  self.id+=1;i=self.id;f=asyncio.get_running_loop().create_future();self.pending[i]=f
  try:
   await self.ws.send_json({'id':i,'op':op,'body':body});return await f
  finally:self.pending.pop(i,None)
 async def close(self):await self.ws.close();await self.reader
