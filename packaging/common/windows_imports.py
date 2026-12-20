"""Inspect the import names of our own PE32+ executable before packaging."""
from pathlib import Path
import struct


def imports(path: Path) -> list[str]:
    data=path.read_bytes()
    assert data[:2]==b'MZ','Expected a Windows executable'
    pe=struct.unpack_from('<I',data,0x3c)[0]
    assert data[pe:pe+4]==b'PE\0\0'
    machine,count=struct.unpack_from('<HH',data,pe+4)
    assert machine==0x8664,'Expected x64 machine type'
    option=pe+24
    assert struct.unpack_from('<H',data,option)[0]==0x20b
    headers=option+struct.unpack_from('<H',data,pe+20)[0]
    sections=[struct.unpack_from('<IIII',data,headers+i*40+8) for i in range(count)]
    def offset(rva):
        for size,start,rawsize,rawstart in sections:
            if start<=rva<start+max(size,rawsize):
                return rawstart+rva-start
        raise ValueError('Import directory is outside the executable sections')
    rva=struct.unpack_from('<I',data,option+120)[0]
    if not rva:
        return []
    at=offset(rva)
    result=[]
    while any(data[at:at+20]):
        name=offset(struct.unpack_from('<I',data,at+12)[0])
        result.append(data[name:data.index(0,name)].decode('ascii'))
        at+=20
    return result
