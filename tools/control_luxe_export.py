# -*- coding: utf-8 -*-
"""Extrae el libro CONTROL_GENERAL_LUXE_2026 a un JSON intermedio para el CRM.

Uso:
    python tools/control_luxe_export.py "ruta\\CONTROL_GENERAL_LUXE_2026.xlsm" salida.json

No escribe en la base del CRM: solo lee el Excel y deja un JSON con clientes,
pedidos, abonos y gastos normalizados. El JSON contiene datos personales de
clientes: no debe subirse al repositorio. La escritura en SQLite la hace
tools/control_luxe_import.mjs.
"""

import datetime as dt
import json
import re
import sys
from collections import defaultdict

import openpyxl

sys.stdout.reconfigure(encoding="utf-8")

ORIGEN = "Control General 2026"
MATERIALES = [
    (r"acero", "Acero inoxidable"),
    (r"cobre", "Cobre"),
    (r"plata", "Plata .925"),
    (r"oro", "Oro"),
    (r"lat[oó]n|metal amarillo", "Latón"),
    (r"cuero", "Cuero vacuno"),
]

METODOS_PAGO = {
    "zelle": "Zelle",
    "tarjeta": "Tarjeta",
    "cash app": "Cash App",
    "stripe": "Stripe",
    "venmo": "Venmo",
    "paypal": "PayPal",
    "wire transfer": "Wire transfer",
    "apple pay": "Apple Pay",
    "apple cash": "Apple Cash",
}

METODOS_GASTO = {
    "transferencia": "Transferencia",
    "tarjeta": "Tarjeta",
    "transferencia dhl": "Transferencia DHL",
}


def clean(value):
    """Texto de una celda: sin espacios repetidos ni caracteres raros de pegado."""
    if value is None:
        return ""
    s = str(value)
    s = s.replace("\u00a0", " ").replace("\u2010", "-").replace("\u2011", "-").replace("\u2013", "-")
    return re.sub(r"\s+", " ", s).strip()


def clean_phone(value):
    s = clean(value)
    s = re.sub(r"\s*-\s*", "-", s)
    s = re.sub(r"\)\s*", ") ", s)
    s = re.sub(r"\(\s+", "(", s)
    # "602) 432-6580" o "209)430-0028" son teléfonos a los que les falta el "(".
    if re.match(r"^\d{3}\)\s*\d", s):
        s = "(" + s
    s = re.sub(r"\)\s*(\d)", r") \1", s)
    s = re.sub(r"\s+", " ", s).strip()
    if len(re.sub(r"\D", "", s)) < 7:
        return ""
    return s


def to_date(value):
    if value is None:
        return ""
    if isinstance(value, dt.datetime):
        return value.strftime("%Y-%m-%d")
    if isinstance(value, dt.date):
        return value.strftime("%Y-%m-%d")
    s = clean(value)
    m = re.match(r"^(\d{4})[-/](\d{1,2})[-/](\d{1,2})", s)
    if m:
        return "%04d-%02d-%02d" % (int(m.group(1)), int(m.group(2)), int(m.group(3)))
    m = re.match(r"^(\d{1,2})[-/](\d{1,2})[-/](\d{4})", s)
    if m:
        return "%04d-%02d-%02d" % (int(m.group(3)), int(m.group(2)), int(m.group(1)))
    return ""


def to_number(value):
    if value is None or value == "":
        return 0.0
    if isinstance(value, (int, float)):
        return float(value)
    s = clean(value).replace(",", ".")
    try:
        return float(s)
    except ValueError:
        return 0.0


def to_int(value, default=1):
    try:
        return max(1, int(round(float(value))))
    except (TypeError, ValueError):
        return default


def canon_metodo(value):
    key = clean(value).lower()
    return METODOS_PAGO.get(key, clean(value))


def canon_metodo_gasto(value):
    key = clean(value).lower()
    return METODOS_GASTO.get(key, clean(value))


def canon_persona(value):
    s = clean(value)
    if s.lower() == "dahiana":
        return "Dahiana"
    return s


def infer_material(producto, detalle):
    texto = (producto + " " + detalle).lower()
    for pattern, nombre in MATERIALES:
        if re.search(pattern, texto):
            return nombre
    return "Por definir"


def map_estado_crm(texto):
    s = clean(texto).lower()
    if "fabricaci" in s or "producci" in s:
        return "En producción"
    if s.startswith("listo"):
        return "Listo"
    if "entreg" in s or "enviad" in s:
        return "Enviado"
    if "cancel" in s:
        return "Cancelado"
    if "aprob" in s:
        return "Aprobado"
    if "dise" in s:
        return "Diseño"
    return "Recibido"


def looks_like_tracking(value):
    s = clean(value)
    if len(s) < 8 or " " in s:
        return False
    return bool(re.search(r"\d", s)) and bool(re.fullmatch(r"[A-Za-z0-9-]+", s))


def order_ref(value):
    s = clean(value)
    if s.isdigit():
        return "PED-%03d" % int(s)
    return "PED-" + s if s else ""


def read_sheet(wb, name):
    ws = wb[name]
    rows = list(ws.iter_rows(values_only=True))
    if not rows:
        return []
    headers = [clean(h) for h in rows[0]]
    out = []
    for num, values in enumerate(rows[1:], start=2):
        if not values or all(clean(v) == "" for v in values):
            continue
        row = {}
        for i, header in enumerate(headers):
            if header:
                row[header] = values[i] if i < len(values) else None
        row["_fila"] = num
        out.append(row)
    return out


def main():
    if len(sys.argv) < 3:
        raise SystemExit("Uso: python tools/control_luxe_export.py <archivo.xlsm> <salida.json>")
    src, dst = sys.argv[1], sys.argv[2]

    wb = openpyxl.load_workbook(src, data_only=True, keep_vba=False, read_only=True)
    pedidos = [r for r in read_sheet(wb, "PEDIDOS") if clean(r.get("ID pedido"))]
    abonos = [r for r in read_sheet(wb, "ABONOS") if clean(r.get("ID pago"))]
    gastos = [r for r in read_sheet(wb, "GASTOS") if clean(r.get("Fecha")) or clean(r.get("Concepto"))]
    produccion = {clean(r.get("ID pedido")): r for r in read_sheet(wb, "PRODUCCION ENVIOS") if clean(r.get("ID pedido"))}
    resumen = {clean(r.get("INDICADOR")): r.get("USD / cantidad") for r in read_sheet(wb, "RESUMEN") if clean(r.get("INDICADOR"))}

    pagos_por_pedido = defaultdict(float)
    for a in abonos:
        pagos_por_pedido[order_ref(a.get("ID pedido"))] += round(to_number(a.get("Monto USD")), 2)

    cuentas_seq = 0
    cuentas = {}
    pedidos_out = []

    for p in pedidos:
        codigo = clean(p.get("ID pedido"))
        cliente = clean(p.get("Cliente"))
        clave = cliente.lower()
        if clave not in cuentas:
            cuentas_seq += 1
            cuentas[clave] = {
                "id": "CTE-LG-%03d" % cuentas_seq,
                "nombre": cliente,
                "telefono": clean_phone(p.get("Contacto")),
                "pedidos": 0,
                "ventas": 0.0,
                "cobrado": 0.0,
            }
        cuenta = cuentas[clave]
        if not cuenta["telefono"]:
            cuenta["telefono"] = clean_phone(p.get("Contacto"))

        order_id = order_ref(codigo)
        producto = clean(p.get("Producto"))
        detalle = clean(p.get("Detalle / numeración"))
        cantidad = to_int(p.get("Cantidad"))
        precio_total = round(to_number(p.get("Precio total USD")), 2)
        precio = round(precio_total / cantidad, 6)
        costo_productos = round(to_number(p.get("Costo productos USD")), 2)
        costo_envio = round(to_number(p.get("Costo envío USD")), 2)
        otros_costos = round(to_number(p.get("Otros costos USD")), 2)
        cobrado = round(pagos_por_pedido.get(order_id, 0.0), 2)
        estado_excel = clean(p.get("Estado fabricación"))
        prod = produccion.get(codigo, {})
        estado_produccion = clean(prod.get("Estado producción")) or estado_excel
        fecha_venta = to_date(p.get("Fecha venta"))
        fecha_compromiso = to_date(p.get("Fecha prevista")) or to_date(prod.get("Fecha estimada"))
        tracking_raw = clean(prod.get("Tracking UPS"))
        created = (fecha_venta + "T12:00:00.000Z") if fecha_venta else ""

        pedidos_out.append({
            "id": order_id,
            "numero": "#" + codigo,
            "codigo_excel": codigo,
            "account_id": cuenta["id"],
            "cuenta": cliente,
            "contacto": cliente,
            "telefono": clean_phone(p.get("Contacto")),
            "producto": producto,
            "material": infer_material(producto, detalle),
            "detalle": detalle,
            "cantidad": cantidad,
            "precio": precio,
            "precio_total": precio_total,
            "anticipo": cobrado,
            "estado": map_estado_crm(estado_produccion or estado_excel),
            "prioridad": "Normal",
            "fecha_compromiso": fecha_compromiso,
            "origen": ORIGEN,
            "fecha_venta": fecha_venta,
            "costo_productos": costo_productos,
            "costo_envio": costo_envio,
            "otros_costos": otros_costos,
            "proveedor": clean(prod.get("Proveedor")),
            "fecha_enviada_fabricar": to_date(prod.get("Fecha enviada a fabricar")),
            "fecha_estimada": to_date(prod.get("Fecha estimada")),
            "fecha_listo": to_date(prod.get("Fecha listo")),
            "fecha_envio": to_date(prod.get("Fecha de envío")),
            "fecha_entrega": to_date(prod.get("Fecha de entrega")),
            "estado_produccion": estado_produccion,
            "tracking_ups": tracking_raw if looks_like_tracking(tracking_raw) else "",
            "observaciones_produccion": clean(prod.get("Observaciones")),
            "notas": clean(p.get("Observaciones")),
            "is_demo": 0,
            "created_at": created,
            "updated_at": created,
        })
        cuenta["pedidos"] += 1
        cuenta["ventas"] += precio_total
        cuenta["cobrado"] += cobrado

    cuentas_out = []
    for c in cuentas.values():
        cuentas_out.append({
            "id": c["id"],
            "nombre": c["nombre"],
            "contacto": c["nombre"],
            "telefono": c["telefono"],
            "tipo": "persona",
            "industria": "",
            "tamano": "",
            "direccion": "",
            "ciudad": "",
            "estado": "",
            "zip": "",
            "email": "",
            "salud": 70,
            "arr": round(c["ventas"], 2),
            "riesgo": "Medio",
            "tags": ORIGEN,
            "notas": "Importado de CONTROL_GENERAL_LUXE_2026 · %d pedido%s" % (c["pedidos"], "" if c["pedidos"] == 1 else "s"),
            "is_demo": 0,
        })

    pagos_out = []
    for a in abonos:
        codigo = clean(a.get("ID pago"))
        fecha = to_date(a.get("Fecha pago"))
        pagos_out.append({
            "id": "ABO-%03d" % int(codigo) if codigo.isdigit() else "ABO-" + codigo,
            "order_id": order_ref(a.get("ID pedido")),
            "fecha_pago": fecha,
            "monto": round(to_number(a.get("Monto USD")), 2),
            "metodo": canon_metodo(a.get("Método")),
            "referencia": clean(a.get("Referencia / comprobante")),
            "registrado_por": canon_persona(a.get("Registrado por")),
            "nota": clean(a.get("Nota")),
            "is_demo": 0,
            "created_at": (fecha + "T12:00:00.000Z") if fecha else "",
        })

    gastos_out = []
    for i, g in enumerate(gastos, start=1):
        fecha = to_date(g.get("Fecha"))
        gastos_out.append({
            "id": "GAS-%03d" % i,
            "fecha": fecha,
            "categoria": clean(g.get("Categoría")),
            "concepto": clean(g.get("Concepto")),
            "valor": round(to_number(g.get("Valor USD")), 2),
            "metodo": canon_metodo_gasto(g.get("Método")),
            "proveedor": canon_persona(g.get("Proveedor / responsable")),
            "order_id": order_ref(g.get("ID pedido (si aplica)")),
            "observaciones": clean(g.get("Observaciones")),
            "is_demo": 0,
            "created_at": (fecha + "T12:00:00.000Z") if fecha else "",
        })

    # Totales calculados con las mismas reglas del CRM para contrastarlos con RESUMEN.
    ventas = round(sum(o["precio_total"] for o in pedidos_out), 2)
    cobros = round(sum(o["anticipo"] for o in pedidos_out), 2)
    saldo = round(sum(o["precio_total"] - o["anticipo"] for o in pedidos_out), 2)
    costos = round(sum(o["costo_productos"] + o["costo_envio"] + o["otros_costos"] for o in pedidos_out), 2)
    total_gastos = round(sum(g["valor"] for g in gastos_out), 2)
    utilidad = round(ventas - costos - total_gastos, 2)
    calculado = {
        "Ventas registradas": ventas,
        "Cobros recibidos": cobros,
        "Saldo por cobrar": saldo,
        "Costos directos": costos,
        "Gastos operativos": total_gastos,
        "Utilidad estimada": utilidad,
        "Pedidos registrados": len(pedidos_out),
        "Pedidos en fabricación": sum(1 for o in pedidos_out if "fabricaci" in o["estado_produccion"].lower()),
        "Pedidos listos para cobrar": sum(1 for o in pedidos_out if o["estado_produccion"].strip().lower() == "listo" and (o["precio_total"] - o["anticipo"]) > 0),
        "Pagos registrados": sum(1 for p in pagos_out if p["monto"] > 0),
    }
    esperado = {}
    for k, v in resumen.items():
        try:
            esperado[k] = float(v)
        except (TypeError, ValueError):
            esperado[k] = v
    diferencias = []
    for k, v in calculado.items():
        if k in esperado and isinstance(esperado[k], float):
            if abs(float(esperado[k]) - float(v)) > 0.011:
                diferencias.append("%s: Excel=%s calculado=%s" % (k, esperado[k], v))
    if diferencias:
        raise SystemExit("El Excel y el cálculo no coinciden:\n  " + "\n  ".join(diferencias))

    payload = {
        "origen": ORIGEN,
        "archivo": src.replace("\\", "/").split("/")[-1],
        "generado": dt.datetime.now().isoformat(timespec="seconds"),
        "accounts": cuentas_out,
        "orders": pedidos_out,
        "payments": pagos_out,
        "expenses": gastos_out,
        "resumen_esperado": esperado,
        "totales": calculado,
    }
    with open(dst, "w", encoding="utf-8") as fh:
        json.dump(payload, fh, ensure_ascii=False, indent=1)

    print("Exportado:", dst)
    print("  Clientes (cuentas):", len(cuentas_out))
    print("  Pedidos:", len(pedidos_out), "| con producción:", sum(1 for o in pedidos_out if o["proveedor"] or o["fecha_enviada_fabricar"]))
    print("  Abonos:", len(pagos_out), "| Gastos:", len(gastos_out))
    for k, v in calculado.items():
        print("  %-28s %s" % (k, v))


if __name__ == "__main__":
    main()
