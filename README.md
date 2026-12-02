# CB Agent Runtime

El binario ofrece un chat de un turno con Gemini. El objetivo es que pueda recuperar conversaciones y ejecutar herramientas autorizadas por agente.

## Estado actual

| Componente | Qué hace hoy |
|---|---|
| [Salud](src/lib.rs#L11) | `GET /health` devuelve estado, nombre y versión del proceso. |
| [Chat](src/main.rs#L17) | `POST /chat` envía el mensaje actual a Gemini y devuelve texto en `reply`. Aplica un timeout de 30 segundos y devuelve HTTP 502 ante errores del proveedor o ausencia de texto. |
| [Configuración](src/main.rs#L67) | Las solicitudes comparten un cliente HTTP, una clave y un modelo de Gemini. |
| [Pruebas](tests/health.rs#L4) | Las pruebas cubren salud y el router del binario con un proveedor simulado. |

El chat exige un token Bearer para la aplicación piloto. Mantén el bind local durante el desarrollo y usa HTTPS si expones el servicio en red.

## Ejecutar

Usa un toolchain compatible con `Cargo.lock`. El manifiesto declara Rust 1.85 y el grafo resuelto para Windows MSVC incluye dependencias que requieren Rust 1.88. En Windows carga el entorno de C++ de Visual Studio y el Windows SDK.

| Variable | Uso |
|---|---|
| `GEMINI_API_KEY` | Obligatoria. Cárgala mediante tu mecanismo de secretos. |
| `GEMINI_MODEL` | Obligatoria. Identificador de un modelo Gemini disponible para tu cuenta. |
| `CB_RUNTIME_CHAT_TOKEN` | Obligatoria. Genera 32 bytes aleatorios, codifícalos como 64 caracteres hexadecimales y comparte el token con la aplicación piloto mediante tu gestor de secretos. |
| `CB_RUNTIME_LARAVEL_URL` | Opcional. Origen de Laravel, sin ruta. HTTPS o HTTP local. |
| `CB_RUNTIME_LARAVEL_TOKEN` | Obligatoria con la URL. Credencial que Rust presenta a Laravel, distinta del token entrante. |
| `CB_RUNTIME_AGENTS_FILE` | Opcional. Ruta al catálogo JSON de agentes que se carga al arrancar. |
| `CB_RUNTIME_ADDR` | Opcional. Por defecto `127.0.0.1:8080`. |
| `RUST_LOG` | Opcional. El filtro predeterminado es `info`. |

El binario lee el entorno del proceso y exige las variables de Gemini y el token de chat antes de habilitar las rutas. Ejecuta `cargo run --locked` desde la raíz. En otra terminal PowerShell con el mismo token cargado, usando la dirección predeterminada:

```powershell
Invoke-RestMethod http://127.0.0.1:8080/health

$chatBody = @{ message = 'Responde con un saludo breve.' } | ConvertTo-Json
Invoke-RestMethod http://127.0.0.1:8080/chat -Method Post -ContentType 'application/json' -Headers @{ Authorization = "Bearer $env:CB_RUNTIME_CHAT_TOKEN" } -Body $chatBody
```

En caso de éxito, el chat devuelve `{"reply":"…"}`. Ejecuta `cargo check --locked` y `cargo test --locked` para verificar la compilación y la prueba de salud. Estos comandos pueden ejecutarse sin credenciales de Gemini.

## Camino hacia un agente

En el flujo previsto, Laravel identifica al usuario y envía su mensaje. Rust autentica a la aplicación, carga las instrucciones, el historial y las herramientas permitidas. Si Gemini propone consultar una cita, Rust valida la llamada y Laravel comprueba el acceso del usuario antes de devolver el dato. Gemini redacta la respuesta con ese dato, Rust registra el turno y Laravel lo entrega por el canal.

| Orden | Capacidad pendiente | Criterio de aceptación |
|---|---|---|
| 1 | **Autenticación y pruebas de chat (implementado).** El router exige un token Bearer y limita el JSON a 64 KiB, el mensaje a 8 KiB y la concurrencia del chat a ocho solicitudes por proceso. Responde HTTP 429 cuando se ocupa el cupo. | Una petición sin credencial válida se rechaza antes de invocar al proveedor. Una válida conserva el campo `reply`. |
| 2 | **Adaptador Gemini y configuración por agente (implementado).** El runtime resuelve las instrucciones y el modelo en Laravel o en un catálogo local. | Dos agentes usan instrucciones distintas y las pruebas reproducen tanto respuestas como fallos del proveedor. |
| 3 | **Aislamiento y memoria.** Resolver empresa y aplicación desde la credencial y guardar conversaciones con expiración. MySQL y SQLx son la opción propuesta. | El contexto sobrevive a un reinicio y las conversaciones de una empresa quedan inaccesibles para otra. |
| 4 | **Herramientas y orquestación.** Registrar herramientas de Laravel por versión, validar argumentos y destinos, aplicar permisos y limitar llamadas. Exigir confirmación e idempotencia en operaciones sensibles. | Un agente autorizado consulta un dato y responde con él. Una llamada fuera de permiso se bloquea y un reintento no duplica una operación confirmada. |
| 5 | **Operación del piloto.** Medir latencia, errores y consumo por turno y aplicar la política de conservación. | Se puede seguir un turno fallido con sus identificadores sin registrar credenciales ni contenido de mensajes. |

El perímetro del chat está implementado para una aplicación piloto. El siguiente paso es añadir aislamiento y memoria. El primer recorrido completo del agente puede usar una herramienta de consulta, como la próxima cita, para verificar el flujo de Laravel a Rust, Gemini y de vuelta al usuario.

## Configurar agentes

Crea `agents.local.json` como archivo UTF-8. Usa IDs únicos y cambia cada valor de `model` por un ID de Gemini habilitado en tu cuenta, sin el prefijo `models/`.

```json
[
  {
    "id": "recepcion",
    "model": "MODELO_GEMINI_RECEPCION",
    "instructions": "Responde como asistente de recepción, de forma breve y cordial."
  },
  {
    "id": "cobranza",
    "model": "MODELO_GEMINI_COBRANZA",
    "instructions": "Responde como asistente de cobranza, con un tono formal."
  }
]
```

En la terminal de arranque, define `$env:CB_RUNTIME_AGENTS_FILE = '.\agents.local.json'` y reinicia el binario. La clave `GEMINI_API_KEY` se comparte entre agentes y se configura en el entorno.

Envía `{"agent_id":"recepcion","message":"Hola"}` al mismo `POST /chat` con el token Bearer. Si omites `agent_id`, el runtime sigue usando `GEMINI_MODEL` con el comportamiento previo. Un ID desconocido devuelve HTTP 404 antes de llamar a Gemini. En esta etapa, el token piloto permite seleccionar cualquier agente del catálogo local.


## Consultar agentes en Laravel

En la terminal del Runtime configura el origen de Laravel y su credencial interna. Cambia el puerto por el de tu servicio Laravel.

```powershell
Remove-Item Env:CB_RUNTIME_AGENTS_FILE -ErrorAction SilentlyContinue
$env:CB_RUNTIME_LARAVEL_URL = 'http://127.0.0.1:8000'
$env:CB_RUNTIME_LARAVEL_TOKEN = Read-Host -MaskInput 'Credencial de Rust para Laravel'
```

Las dos variables se configuran juntas. Cuando están activas, cada petición autenticada con `agent_id` consulta `GET /api/internal/agents/{agent_id}` con el token saliente y `Accept: application/json`. Laravel debe responder HTTP 200 con `{"id":"recepcion","model":"<id-de-modelo>","instructions":"Responde brevemente."}`. El ID devuelto debe coincidir con el solicitado.

Rust consulta la configuración en cada turno. El endpoint puede responder 404 para un agente ausente, desactivado o fuera del ámbito. Rust devuelve 502 ante otros rechazos, fallos de conexión o respuestas inválidas y 504 al superar el plazo de cinco segundos. En esos casos el turno termina antes de llamar a Gemini. Considera ese plazo además del de Gemini al configurar el timeout del cliente que llama a `/chat`.

Si omites `agent_id`, el Runtime usa `GEMINI_MODEL` sin consultar Laravel. Por ahora hay un solo token entrante y una sola conexión con Laravel. Laravel debe limitar la credencial saliente al ámbito autorizado del piloto.
