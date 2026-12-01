"""Read credentials from the same short-lived enrollment script as a node installer."""
import json,re,urllib.request
def configuration(result):
 url=re.search(r"'(https?://[^']+/install/[a-f0-9]{64}/install.sh)'",result['command']).group(1)
 script=urllib.request.urlopen(url,timeout=15).read().decode()
 assert 'YJVIst/Astriva-node' in script
 return json.loads(script.split("<<'ASTRIVA_CONFIG'\n")[1].split('\nASTRIVA_CONFIG')[0])
def renew(client,sid):return configuration(client.call(f'/admin/servers/{sid}/failover','POST',{})[0])
