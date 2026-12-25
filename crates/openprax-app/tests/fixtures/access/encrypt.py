#!/usr/bin/env python3
"""Encrypts praxis-2010.accdb with a password, like Access 2010 and later does.

    python3 -I encrypt.py praxis-2010.accdb praxis-2010-kennwort.accdb <password>

Written from MS-OFFCRYPTO (2.3.4.10 to 2.3.4.13, agile encryption: AES-128,
SHA-1, 100,000 rounds), not from the reader that is tested with it. Page 0
stays readable. Needs the package cryptography.
"""
import base64, hashlib, os, struct, sys
from cryptography.hazmat.primitives.ciphers import Cipher,algorithms,modes
src,dst,pw=sys.argv[1:4]
sha=lambda b: hashlib.sha1(b).digest()
def cbc(key,iv,data):
    e=Cipher(algorithms.AES(key),modes.CBC(iv)).encryptor(); return e.update(data)+e.finalize()
def rc4(key,data):
    s=list(range(256)); j=0
    for i in range(256): j=(j+s[i]+key[i%len(key)])%256; s[i],s[j]=s[j],s[i]
    i=j=0; out=bytearray()
    for c in data:
        i=(i+1)%256; j=(j+s[i])%256; s[i],s[j]=s[j],s[i]; out.append(c^s[(s[i]+s[j])%256])
    return bytes(out)
d=bytearray(open(src,'rb').read()); P=4096
head=rc4(bytes.fromhex('c7da396b'),bytes(d[0x18:0x18+128])); enckey=struct.unpack_from('<I',head,0x3e-0x18)[0]
spin=100000; psalt=os.urandom(16); ksalt=os.urandom(16); dbkey=os.urandom(16)
h=sha(psalt+pw.encode('utf-16le'))
for i in range(spin): h=sha(struct.pack('<I',i)+h)
key=lambda block: sha(h+bytes.fromhex(block))[:16]
ver=os.urandom(16); pad=lambda b: b+b'\0'*(-len(b)%16); b64=lambda b: base64.b64encode(b).decode()
attrs='saltSize="16" blockSize="16" keyBits="128" hashSize="20" cipherAlgorithm="AES" cipherChaining="ChainingModeCBC" hashAlgorithm="SHA1"'
xml=('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\r\n<encryption xmlns="http://schemas.microsoft.com/office/2006/encryption" xmlns:p="http://schemas.microsoft.com/office/2006/keyEncryptor/password">'
 f'<keyData {attrs} saltValue="{b64(ksalt)}"/><keyEncryptors><keyEncryptor uri="http://schemas.microsoft.com/office/2006/keyEncryptor/password">'
 f'<p:encryptedKey spinCount="{spin}" {attrs} saltValue="{b64(psalt)}" encryptedVerifierHashInput="{b64(cbc(key("fea7d2763b4b9e79"),psalt,ver))}" '
 f'encryptedVerifierHashValue="{b64(cbc(key("d7aa0f6d3061344e"),psalt,pad(sha(ver))))}" encryptedKeyValue="{b64(cbc(key("146e0be7abacd0d6"),psalt,dbkey))}"/></keyEncryptor></keyEncryptors></encryption>').encode()
info=struct.pack('<HHI',4,4,0x40)+xml
for p in range(1,len(d)//P):
    iv=sha(ksalt+struct.pack('<I',p^enckey))[:16]; d[p*P:p*P+P]=cbc(dbkey,iv,bytes(d[p*P:p*P+P]))
d[0x299:0x299+2]=struct.pack('<H',len(info)); d[0x29b:0x29b+len(info)]=info
open(dst,'wb').write(d); print('encrypted,',len(d)//P,'pages, header',len(info),'bytes')
