"""Build small, reproducible, macro-free OpenDocument starter documents."""
from pathlib import Path
from zipfile import ZipFile, ZipInfo
import sys

def odf(directory, extension, kind, body):
    mime = 'application/vnd.oasis.opendocument.' + kind
    ns = 'urn:oasis:names:tc:opendocument:xmlns:'
    declarations = ' '.join(f'xmlns:{n}="{ns}{n}:1.0"' for n in ('office','text','table','draw','presentation'))
    content = (f'<office:document-content {declarations} office:version="1.2">'
               f'<office:body><office:{kind}>{body}</office:{kind}></office:body>'
               '</office:document-content>')
    manifest = (f'<manifest:manifest xmlns:manifest="{ns}manifest:1.0" manifest:version="1.2">'
                f'<manifest:file-entry manifest:full-path="/" manifest:media-type="{mime}"/>'
                '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>'
                '</manifest:manifest>')
    with ZipFile(directory / ('blank.' + extension), 'w') as archive:
        for path, data in [('mimetype',mime), ('content.xml',content), ('META-INF/manifest.xml',manifest)]:
            archive.writestr(ZipInfo(path), data)

root = Path(sys.argv[1])
root.mkdir(parents=True, exist_ok=True)
odf(root, 'odt', 'text', '<text:p/>')
odf(root, 'ods', 'spreadsheet', '<table:table table:name="1"><table:table-column/><table:table-row><table:table-cell/></table:table-row></table:table>')
odf(root, 'odp', 'presentation', '<draw:page draw:name="1" draw:master-page-name="Default"/>')
for suffix, data in {'txt':'', 'md':'# ', 'csv':'', 'json':'{}\n', 'sh':'#!/bin/sh\n',
                     'html':'<!doctype html>\n<html>\n<head>\n<meta charset="utf-8">\n<title></title>\n</head>\n<body>\n</body>\n</html>\n'}.items():
    (root / ('blank.' + suffix)).write_text(data)
