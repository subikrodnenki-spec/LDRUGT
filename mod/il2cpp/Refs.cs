// Только объявления, как и в `mod/Refs.cs`: из них собираются заготовки
// библиотек для игр на IL2CPP. В игре вместо них работают настоящие BepInEx 6
// и библиотеки, которые он сам готовит при первом запуске.
#pragma warning disable CS0626, CS0649, CS0067, CS8618
#if INTEROP
using System;
namespace Il2CppInterop.Runtime.InteropTypes
{
    public class Il2CppObjectBase
    {
        public Il2CppObjectBase(IntPtr pointer) { }
        public IntPtr Pointer { get { return IntPtr.Zero; } }
    }
}
namespace Il2CppInterop.Runtime.InteropTypes.Arrays
{
    public abstract class Il2CppArrayBase<T> : Il2CppObjectBase
    {
        protected Il2CppArrayBase(IntPtr pointer) : base(pointer) { }
        public int Length { get { return 0; } }
        public abstract T this[int index] { get; set; }
    }
    public class Il2CppReferenceArray<T> : Il2CppArrayBase<T> where T : Il2CppObjectBase
    {
        public Il2CppReferenceArray(IntPtr nativeObject) : base(nativeObject) { }
        public override T this[int index] { get { return null; } set { } }
    }
}
#elif SYSTEM
using System;
using Il2CppInterop.Runtime.InteropTypes;
namespace Il2CppSystem
{
    public class Object : Il2CppObjectBase
    {
        public Object(IntPtr pointer) : base(pointer) { }
        public Type GetIl2CppType() { return null; }
    }
    public class Type : Object
    {
        public Type(IntPtr pointer) : base(pointer) { }
        public virtual string FullName { get { return null; } }
        public virtual string AssemblyQualifiedName { get { return null; } }
    }
}
#elif UNITY
using System;
using Il2CppInterop.Runtime.InteropTypes.Arrays;
namespace UnityEngine
{
    public class Object : Il2CppSystem.Object
    {
        public Object(IntPtr pointer) : base(pointer) { }
        public int GetInstanceID() { return 0; }
        public static Il2CppReferenceArray<Object> FindObjectsOfType(Il2CppSystem.Type type) { return null; }
    }
    public sealed class Resources : Il2CppSystem.Object
    {
        public Resources(IntPtr pointer) : base(pointer) { }
        public static Il2CppReferenceArray<Object> FindObjectsOfTypeAll(Il2CppSystem.Type type) { return null; }
    }
    public class Component : Object
    {
        public Component(IntPtr pointer) : base(pointer) { }
        public Transform transform { get { return null; } }
        public Component GetComponent(Il2CppSystem.Type type) { return null; }
    }
    public class Transform : Component
    {
        public Transform(IntPtr pointer) : base(pointer) { }
        public Transform parent { get { return null; } set { } }
    }
    public class RectTransform : Transform
    {
        public RectTransform(IntPtr pointer) : base(pointer) { }
        public Rect rect { get { return default(Rect); } }
    }
    public struct Vector2 { public float x, y; public Vector2(float x, float y) { this.x = x; this.y = y; } }
    public struct Rect { public float width { get; set; } public float height { get; set; } }
    public class Behaviour : Component { public Behaviour(IntPtr pointer) : base(pointer) { } }
    public class MonoBehaviour : Behaviour { public MonoBehaviour(IntPtr pointer) : base(pointer) { } }
    public static class Time { public static int frameCount { get { return 0; } } public static float unscaledTime { get { return 0; } } }
}
#elif CORE
using System;
[assembly: System.Reflection.AssemblyVersion("6.0.0.0")]
namespace BepInEx
{
    [AttributeUsage(AttributeTargets.Class)]
    public class BepInPlugin : Attribute { public BepInPlugin(string GUID, string Name, string Version) { } }
}
namespace BepInEx.Logging
{
    public class ManualLogSource
    {
        public void LogInfo(object data) { }
        public void LogWarning(object data) { }
        public void LogError(object data) { }
    }
}
#elif PRELOADER
using System;
[assembly: System.Reflection.AssemblyVersion("6.0.0.0")]
namespace BepInEx.Preloader.Core.Patching
{
    [AttributeUsage(AttributeTargets.Class)]
    public class PatcherPluginInfoAttribute : Attribute { public PatcherPluginInfoAttribute(string GUID, string Name, string Version) { } }
    public abstract class BasePatcher
    {
        public Logging.ManualLogSource Log { get { return null; } }
        public virtual void Initialize() { }
    }
}
#elif LOADER
[assembly: System.Reflection.AssemblyVersion("6.0.0.0")]
namespace BepInEx.Unity.IL2CPP
{
    public abstract class BasePlugin
    {
        public Logging.ManualLogSource Log { get { return null; } }
        public abstract void Load();
        public T AddComponent<T>() where T : Il2CppInterop.Runtime.InteropTypes.Il2CppObjectBase { return null; }
    }
}
#endif
