import sys
from fontTools.ttLib import TTFont
from fontTools import subset
from fontTools.varLib import instancer
f=TTFont(sys.argv[1]); m={}
g=f['GSUB'].table
for fr in g.FeatureList.FeatureRecord:
    if fr.FeatureTag=='tnum':
        for i in fr.Feature.LookupListIndex:
            for st in g.LookupList.Lookup[i].SubTable: m.update(getattr(st,'ExtSubTable',st).mapping)
f=instancer.instantiateVariableFont(f,{'wdth':100})
for t in f['cmap'].tables:
    for c,n in list(t.cmap.items()):
        if n in m and chr(c) in '0123456789+−': t.cmap[c]=m[n]
a,l=f['hmtx']['space']; f['hmtx']['space']=(a+90,l)
o=subset.Options(); o.layout_features=[]; o.notdef_outline=True; o.name_IDs=['*']; o.glyph_names=False; o.hinting=False
o.drop_tables+=['GPOS','GDEF','GSUB']
s=subset.Subsetter(o)
s.populate(unicodes=list(range(0x20,0x7f))+list(range(0xa0,0x180))+[0x2013,0x2014,0x2018,0x2019,0x201c,0x201d,0x2022,0x2026,0x2212,0x221e,0xd7])
s.subset(f); f.save(sys.argv[2])
i=instancer.instantiateVariableFont(TTFont(sys.argv[2]),{'wght':500}); cm=i.getBestCmap()
print([i['hmtx'][cm[c]][0] for c in range(0x20,0x7f)]); print(0x221e in cm, 0x2212 in cm, i['head'].unitsPerEm)
