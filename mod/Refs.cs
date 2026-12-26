// Только объявления: из них собираются заготовки библиотек, с которыми
// компилируется мод. В игре вместо них работают настоящие BepInEx, Unity и
// TextMesh Pro, поэтому чужие файлы в проекте не нужны.
#pragma warning disable CS0626, CS0649, CS0067, CS8618
#if BEPINEX
using System;
// Мод рассчитан на BepInEx 5, это видно по версии библиотеки.
[assembly: System.Reflection.AssemblyVersion("5.4.0.0")]
namespace BepInEx
{
    [AttributeUsage(AttributeTargets.Class)]
    public class BepInPlugin : Attribute { public BepInPlugin(string GUID, string Name, string Version) { } }
    public abstract class BaseUnityPlugin : UnityEngine.MonoBehaviour
    {
        protected Logging.ManualLogSource Logger { get { return null; } }
    }
}
namespace BepInEx.Logging
{
    public class ManualLogSource
    {
        public void LogInfo(object data) { }
        public void LogWarning(object data) { }
    }
}
#elif UNITY
namespace UnityEngine
{
    public class Object
    {
        public string name { get; set; }
        public HideFlags hideFlags { get; set; }
        public static void DontDestroyOnLoad(Object target) { }
        public int GetInstanceID() { return 0; }
        public static Object[] FindObjectsOfType(System.Type type) { return null; }
        public static bool operator ==(Object x, Object y) { return false; }
        public static bool operator !=(Object x, Object y) { return false; }
        public override bool Equals(object other) { return false; }
        public override int GetHashCode() { return 0; }
    }
    public sealed class Resources { public static Object[] FindObjectsOfTypeAll(System.Type type) { return null; } }
    public enum HideFlags { HideAndDontSave = 61 }
    public class Component : Object
    {
        public Transform transform { get { return null; } }
        public Component GetComponent(System.Type type) { return null; }
        public T[] GetComponents<T>() { return null; }
    }
    public class Transform : Component { public Transform parent { get; set; } }
    public class RectTransform : Transform { public Rect rect { get { return default(Rect); } } }
    public struct Vector2 { public float x, y; public Vector2(float x, float y) { this.x = x; this.y = y; } }
    public struct Rect { public float width { get; set; } public float height { get; set; } }
    public class Behaviour : Component { }
    public class MonoBehaviour : Behaviour { }
    public class ScriptableObject : Object { }
    public static class Mathf
    {
        public static float Abs(float f) { return 0; }
        public static float Round(float f) { return 0; }
        public static float Clamp(float value, float min, float max) { return 0; }
    }
    public static class Time { public static int frameCount { get { return 0; } } public static float unscaledTime { get { return 0; } } }
    public sealed class GameObject : Object
    {
        public GameObject(string name) { }
        public T AddComponent<T>() where T : Component { return null; }
    }
}
#elif FONT
namespace UnityEngine
{
    public sealed class Font : Object { public Font(string name) { } }
}
#elif TMP
using System.Collections.Generic;
using UnityEngine;
namespace TMPro
{
    public class FastAction<A> { public void Add(System.Action<A> rhs) { } }
    public static class TMPro_EventManager
    {
        public static readonly FastAction<Object> TEXT_CHANGED_EVENT = new FastAction<Object>();
    }
    public class TMP_Asset : ScriptableObject { }
    public class TMP_TextElement { }
    public class TMP_Character : TMP_TextElement { }
    public class TMP_FontAsset : TMP_Asset
    {
        public Dictionary<uint, TMP_Character> characterLookupTable { get { return null; } }
    }
    public struct TMP_LineInfo { public int firstCharacterIndex; public int lastCharacterIndex; }
    public struct TMP_CharacterInfo { public char character; }
    public class TMP_TextInfo
    {
        public int characterCount; public int lineCount;
        public TMP_CharacterInfo[] characterInfo; public TMP_LineInfo[] lineInfo;
    }
    public class TMP_Text : MonoBehaviour
    {
        public string text { get; set; }
        public TMP_FontAsset font { get; set; }
        public float fontSize { get; set; }
        public float fontSizeMin { get; set; }
        public float fontSizeMax { get; set; }
        public bool enableAutoSizing { get; set; }
        public float characterSpacing { get; set; }
        public float wordSpacing { get; set; }
        public float preferredWidth { get { return 0; } }
        public float preferredHeight { get { return 0; } }
        public TMP_TextInfo textInfo { get { return null; } }
        public RectTransform rectTransform { get { return null; } }
        public virtual void SetAllDirty() { }
    }
}
#endif
