// Несколько раз в секунду осматривает все надписи на экране. Так заметна любая
// надпись, как бы игра её ни меняла.
using System;
using System.Collections.Generic;
using BepInEx.Logging;
using UnityEngine;
#if IL2CPP
using Il2CppInterop.Runtime;
#endif

namespace Ugt
{
    public class Watcher : MonoBehaviour
    {
        private const float Pause = 0.1f;
        private const int Limit = 4000, MostFailures = 20;
        private const string Mesh = "TMPro.TMP_Text, Unity.TextMeshPro", Plain = "UnityEngine.UI.Text, UnityEngine.UI";

        internal static ManualLogSource Log;
        private static readonly Dictionary<int, Label> Labels = new Dictionary<int, Label>();
        private static float next;
        private static int failures;
        private static bool changed;

#if IL2CPP
        private static Fonts fonts;

        public Watcher(IntPtr pointer) : base(pointer) { }
#endif

        public void LateUpdate()
        {
            Limits.Reset();
            var now = Time.unscaledTime;
            if (now < next || failures > MostFailures) return;
            next = now + Pause;
            if (Labels.Count > Limit) Labels.Clear();
            LookAt(Mesh, true, now);
            LookAt(Plain, false, now);
            Ahead.Look(now, Mesh, Plain);
        }

        private static void LookAt(string kind, bool isMesh, float now)
        {
            var type = Members.Class(kind);
            if (type == null) return;
#if IL2CPP
            var found = UnityEngine.Object.FindObjectsOfType(Il2CppType.From(type));
#else
            var found = UnityEngine.Object.FindObjectsOfType(type);
#endif
            for (var index = 0; index < found.Length; index++)
            {
                try
                {
                    Label label;
                    var id = found[index].GetInstanceID();
                    if (!Labels.TryGetValue(id, out label)) Labels[id] = label = Create(found[index], type, isMesh);
                    var resized = label.Look(now);
#if IL2CPP
                    if (isMesh && label.IsNew) (fonts ?? (fonts = new Fonts(Log))).Check(label.Text);
#endif
                    if (!resized || changed) continue;
                    changed = true;
                    Log.LogInfo("Надписи подгоняются по размеру");
                }
                catch (Exception error)
                {
                    // Одна странная надпись не должна мешать остальным.
                    if (++failures <= 3) Log.LogWarning("Надпись не проверена: " + error);
                }
            }
        }

        private static Label Create(UnityEngine.Object source, Type type, bool isMesh)
        {
#if IL2CPP
            var component = (Component)Members.Wrap(source, typeof(Component));
            var box = Members.Wrap(component.transform, typeof(RectTransform)) as RectTransform;
            var exact = Members.Exact(source);
            return new Label(type.IsInstanceOfType(exact) ? exact : Members.Wrap(source, type), box, isMesh, false);
#else
            // Размер букв TextMesh Pro здесь меняет `Fitting.cs`.
            return new Label(source, ((Component)source).transform as RectTransform, isMesh, isMesh);
#endif
        }
    }
}
