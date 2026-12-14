"""Vérifier hors ligne un redémarrage de laboratoire et la remise de son observateur."""
import argparse
import json
from pathlib import Path
import re
import sys


def unique(pairs):
    """Refuser les clés répétées, même dans les objets imbriqués."""
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("clé JSON répétée")
    return result


def require(condition, reason):
    """Interrompre la validation avec un motif sûr, même sous python -O."""
    if not condition:
        raise ValueError(reason)


def number(n):
    """Les identités numériques positives n'admettent ni booléen ni flottant."""
    return type(n) is int and n > 0


def verify(events, expected, binaries, receipt, recipe):
    """Rapprocher témoins ordonnés et reçu de banc avec les données attendues.

    Lecture seule. Les traces doivent venir d'un conducteur contrôlé séparément.
    Les incohérences lèvent ValueError, TypeError ou KeyError. Aucun événement
    du banc ne qualifie une reprise authentifiée ni ne déclenche une action.
    """
    phases = ('isolated', 'started', 'visible', 'checkpoint', 'exited', 'reaped')
    order = ['controller', *phases, *('receipt' if p == 'checkpoint' else p for p in phases), 'complete']
    require([e['event'] for e in events] == order, "ordre ou unicité des événements")
    times = [e['time'] for e in events]
    require(all(map(number, times)) and all(a < b for a, b in zip(times, times[1:])), "horloge")
    start = events[0]
    profile = start['profile']
    require(start['fresh'] is True and type(profile) is list and len(profile) == 2
            and all(map(number, profile)), "profil initial")
    require(set(binaries) == {'desktop', 'server', 'assets'} and
            all(re.fullmatch('[0-9a-f]{64}', h) for h in [*binaries.values(), expected['sha256']]),
            "empreintes attendues")
    require(expected['task'].strip() and expected['step'].strip() and number(expected['revision']),
            "mandat incomplet")
    names = ('pid', 'net', 'ipc', 'mnt', 'user')
    seen = {key: set() for key in names}
    for record in (start, events[1], events[7]):
        for key in names:
            token = record['ns'][key]
            require(re.fullmatch(key + r':\[[1-9][0-9]*\]', token) and token not in seen[key],
                    "isolation non établie")
            seen[key].add(token)
    previous = 0
    for seq, offset in enumerate((1, 7), 1):
        block = events[offset:offset+6]
        require(all(number(e['seq']) and e['seq'] == seq for e in block), "génération")
        _, created, view, step, exit_event, reaped = block
        ident = view['identity']
        require(number(ident['pid']) and number(created['pid']) and ident['pid'] == created['pid']
                and number(ident['ticks']) and ident['ticks'] > previous, "identité du client")
        previous = ident['ticks']
        exe = ident['exe']
        require(exe.startswith('/') and start['binaries'][exe] == binaries['desktop']
                and start['binaries'][str(Path(exe).parent/'resources/app.asar')] == binaries['assets'],
                "client inattendu")
        require(type(view['windows']) is list and any(w['id'] and w['klass'].strip()
                for w in view['windows']), "fenêtre absente")
        require(type(view['servers']) is list and view['servers'], "serveur absent")
        for child in view['servers']:
            require(child['exe'] == str(Path(exe).parent/'resources/codex')
                    and start['binaries'][child['exe']] == binaries['server']
                    and number(child['pid']) and child['pid'] != ident['pid']
                    and number(child['ticks']) and child['ticks'] >= previous, "serveur inattendu")
        require(type(exit_event['rc']) is int and exit_event['rc'] in ((-9,) if seq == 1 else (-15, 0)),
                "arrêt non confirmé")
        require(reaped['profile'] == profile and all(map(number, reaped['profile'])), "profil différent")
        business = {k: v for k, v in step.items() if k not in ('event', 'seq', 'time')}
        require(number(step['revision']) and all(step[k] == v for k, v in expected.items()),
                "étape étrangère")
        if seq == 1:
            require(business == expected, "point de reprise ambigu")
        else:
            require(business == receipt and number(receipt['revision'])
                    and receipt['owner'] == 'fixture-observer' and receipt['outcome'] == 'PASS'
                    and receipt['recipe'] == recipe and recipe.strip()
                    and set(receipt) == set(expected) | {'owner', 'recipe', 'outcome'}, "remise non rapprochée")
    return dict(exit_to_window_ns=events[9]['time'] - events[5]['time'], desktop_restart=True, observer_receipts=1, native_thread="unverified",
                restart_to_window_ns=events[9]['time'] - events[6]['time'])


def main():
    """Lire les pièces JSON et les ancrages indépendants. Sortir 2 sur preuve insuffisante."""
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('trace', 'receipt', 'recipe', 'task', 'step', 'sha256', 'desktop', 'server', 'assets'):
        parser.add_argument('--' + key, required=True)
    parser.add_argument('--revision', required=True, type=int)
    args = vars(parser.parse_args())
    try:
        events = [json.loads(line, object_pairs_hook=unique)
                  for line in Path(args['trace']).read_bytes().splitlines()]
        receipt = json.loads(Path(args['receipt']).read_bytes(), object_pairs_hook=unique)
        result = verify(events, {k: args[k] for k in ('task', 'step', 'revision', 'sha256')},
                        {k: args[k] for k in ('desktop', 'server', 'assets')}, receipt, args['recipe'])
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RecursionError) as error:
        print("Preuve refusée", type(error).__name__,
              str(error) if type(error) is ValueError else "vérifier les pièces et leur format",
              file=sys.stderr)
        return 2
    print(json.dumps(result), flush=True)
    return 0


if __name__ == '__main__':
    sys.exit(main())
