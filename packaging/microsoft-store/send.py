#!/usr/bin/env python3
"""Envía a la Microsoft Store un MSIX ya probado, como actualización de la app publicada.

    send.py check           entra y enseña cómo está la app; no cambia nada
    send.py send CARPETA    envía el paquete que package.ps1 dejó en CARPETA

Solo cambian el paquete y las novedades (news.json): el resto de la ficha se devuelve como la dio
la tienda. Necesita AZURE_AD_TENANT_ID, AZURE_AD_APPLICATION_CLIENT_ID y AZURE_AD_APPLICATION_SECRET.
Sale de tools/send_to_store.py de Leaf.
API: https://learn.microsoft.com/windows/uwp/monetize/manage-app-submissions
"""
import json
import os
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

STORE_ID = '9NGGPZPW4TZ8'
SOURCE = Path(__file__).resolve().parent
API = f'https://manage.devcenter.microsoft.com/v1.0/my/applications/{STORE_ID}'
FAILED = {'CommitFailed', 'PreProcessingFailed', 'CertificationFailed', 'PublishFailed', 'ReleaseFailed', 'Canceled'}


def request(method, url, data=None, headers=None):
    call = urllib.request.Request(url, data=data, method=method, headers=headers or {})
    try:
        with urllib.request.urlopen(call, timeout=600) as answer:
            body = answer.read()
    except urllib.error.HTTPError as error:
        # La dirección de subida lleva su propia clave: solo se enseñan el servidor y la respuesta.
        sys.exit(f'{method} {urllib.parse.urlsplit(url).netloc}: {error.code} {error.read().decode(errors="replace")[:1500]}')
    return json.loads(body) if body.strip().startswith(b'{') else {}


def sign_in():
    names = 'AZURE_AD_TENANT_ID', 'AZURE_AD_APPLICATION_CLIENT_ID', 'AZURE_AD_APPLICATION_SECRET'
    values = [os.environ.get(name, '').strip() for name in names]
    if not all(values):
        sys.exit('Faltan los secretos ' + ', '.join(name for name, value in zip(names, values) if not value))
    form = urllib.parse.urlencode({
        'grant_type': 'client_credentials', 'client_id': values[1], 'client_secret': values[2],
        'scope': 'https://manage.devcenter.microsoft.com/.default'})
    token = request('POST', f'https://login.microsoftonline.com/{values[0]}/oauth2/v2.0/token', form.encode())
    headers = {'Authorization': 'Bearer ' + token['access_token'], 'Content-Type': 'application/json'}

    def store(method, path='', body=None):
        # Un cuerpo vacío también necesita su longitud.
        data = json.dumps(body).encode() if body is not None else b'' if method == 'POST' else None
        return request(method, API + path, data, headers)
    return store


def show(submission):
    print(f"Envío {submission['id']}: {submission.get('status')}")
    print(f"  precio {submission.get('pricing', {}).get('priceId')}, visibilidad {submission.get('visibility')}, "
          f"publicación {submission.get('targetPublishMode')}")
    for package in submission.get('applicationPackages', []):
        print(f"  paquete {package.get('fileName')} {package.get('version')} {package.get('fileStatus')}")
    for language, listing in submission.get('listings', {}).items():
        base = listing['baseListing']
        print(f"  {language}: {base.get('title')}, {len(base.get('images') or [])} imágenes, "
              f"novedades: {(base.get('releaseNotes') or 'ninguna')[:70]!r}")


def update(submission, package, notes):
    """Cambia solo los paquetes y las novedades de un envío copiado del publicado."""
    if submission.get('pricing', {}).get('priceId') != 'Free':
        raise ValueError('La tienda no ha devuelto el precio como gratis')
    for old in submission['applicationPackages']:
        old['fileStatus'] = 'PendingDelete'
    submission['applicationPackages'].append({
        'fileName': package, 'fileStatus': 'PendingUpload',
        'minimumDirectXVersion': 'None', 'minimumSystemRam': 'None'})
    for language, listing in submission['listings'].items():
        listing['baseListing']['releaseNotes'] = notes[language.split('-')[0].lower()]
    return submission


def number(version):
    return tuple(int(part) for part in version.split('.'))


def send(store, folder):
    package = json.loads((folder / 'package.json').read_text(encoding='utf-8-sig'))
    notes = json.loads((SOURCE / 'news.json').read_text(encoding='utf-8'))
    if package['petal'].split('-windows.')[0] != notes['version']:
        sys.exit(f"news.json habla de {notes['version']}, no de {package['petal']}")
    app = store('GET')
    if app.get('pendingApplicationSubmission'):
        sys.exit('Ya hay una actualización en marcha: hay que terminarla o borrarla en Partner Center')
    published = store('GET', f"/submissions/{app['lastPublishedApplicationSubmission']['id']}")
    show(published)
    for old in published['applicationPackages']:
        if number(package['version']) <= number(old['version']):
            sys.exit(f"La tienda ya tiene {old['version']}")

    draft = store('POST', '/submissions')
    path = f"/submissions/{draft['id']}"
    try:
        upload = draft['fileUploadUrl'].replace('+', '%2B')
        print(f'::add-mask::{upload}')
        store('PUT', path, update(draft, package['file'], notes))
        with tempfile.TemporaryDirectory() as work:
            bundle = Path(work, 'package.zip')
            with zipfile.ZipFile(bundle, 'w', zipfile.ZIP_STORED) as archive:
                archive.write(folder / package['file'], package['file'])
            request('PUT', upload, bundle.read_bytes(), {'x-ms-blob-type': 'BlockBlob', 'Content-Type': 'application/zip'})
        show(store('GET', path))
    except BaseException:
        print('Sin enviar: se borra el borrador')
        store('DELETE', path)
        raise
    store('POST', path + '/commit')
    for _ in range(40):
        time.sleep(30)
        state = store('GET', path + '/status')
        details = state.get('statusDetails') or {}
        print(state['status'], json.dumps({key: details[key] for key in ('errors', 'warnings') if details.get(key)}))
        if state['status'] in FAILED:
            sys.exit('La tienda no ha aceptado la actualización')
        if state['status'] not in ('PendingCommit', 'CommitStarted'):
            print(f"STORE_UPDATE_SENT {package['petal']}, {package['version']}")
            return
    sys.exit('La tienda sigue procesando la actualización: mirar en Partner Center')


def main():
    if sys.argv[1:] == ['check']:
        store = sign_in()
        app = store('GET')
        print(f"{app['primaryName']} ({app['packageIdentityName']})")
        for key in 'lastPublishedApplicationSubmission', 'pendingApplicationSubmission':
            if app.get(key):
                show(store('GET', f"/submissions/{app[key]['id']}"))
        print('STORE_ACCESS_OK')
    elif len(sys.argv) == 3 and sys.argv[1] == 'send':
        send(sign_in(), Path(sys.argv[2]))
    else:
        sys.exit(__doc__)


if __name__ == '__main__':
    main()
