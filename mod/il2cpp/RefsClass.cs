// Объявления для `ShortFields.cs`: то, как Il2CppInterop описывает классы игры.
// Имена и порядок взяты из Il2CppInterop 1.6 (LGPL-3.0), своего кода здесь нет.
using Il2CppInterop.Runtime.Runtime.VersionSpecific.Type;
namespace Il2CppInterop.Runtime
{
    public static class IL2CPP { public static int il2cpp_class_get_flags(System.IntPtr klass) { return 0; } }
}
namespace Il2CppInterop.Runtime.Runtime
{
    public enum Il2CppClassAttributes : uint { }
    public struct Il2CppClass { }
    public struct Il2CppImage { }
    public struct Il2CppFieldInfo { }
    public struct Il2CppMethodInfo { }
    public struct Il2CppRuntimeInterfaceOffsetPair { }
    public struct Il2CppRuntimeInterfaceData { }
    public struct VirtualInvokeData { }
    public interface INativeStruct { nint Pointer { get; } }
    public interface INativeStructHandler { int Size { get; } }
    public static class UnityVersionHandler { }
}
namespace Il2CppInterop.Runtime.Runtime.VersionSpecific.Type
{
    public interface INativeTypeStruct : INativeStruct { }
}
namespace Il2CppInterop.Runtime.Runtime.VersionSpecific.Class
{
    public interface INativeClassStructHandler : INativeStructHandler
    {
        INativeClassStruct CreateNewStruct(int vTableSlots);
        unsafe INativeClassStruct Wrap(Il2CppClass* pointer);
    }
    public interface INativeClassStruct : INativeStruct
    {
        unsafe VirtualInvokeData* VTable { get; }
        unsafe Il2CppClass* ClassPointer { get; }
        INativeTypeStruct ByValArg { get; }
        INativeTypeStruct ThisArg { get; }
        bool HasCombinedInterfaceData { get; }
        ref uint InstanceSize { get; }
        ref ushort VTableCount { get; }
        ref ushort InterfaceCount { get; }
        ref ushort InterfaceOffsetsCount { get; }
        ref byte TypeHierarchyDepth { get; }
        ref byte MinimumAlignment { get; }
        ref int NativeSize { get; }
        ref uint ActualSize { get; }
        ref ushort MethodCount { get; }
        ref ushort FieldCount { get; }
        ref Il2CppClassAttributes Flags { get; }
        ref nint Name { get; }
        ref nint Namespace { get; }
        unsafe ref Il2CppImage* Image { get; }
        unsafe ref Il2CppClass* Parent { get; }
        unsafe ref Il2CppClass* ElementClass { get; }
        unsafe ref Il2CppClass* CastClass { get; }
        unsafe ref Il2CppClass* DeclaringType { get; }
        unsafe ref Il2CppClass* Class { get; }
        unsafe ref Il2CppFieldInfo* Fields { get; }
        unsafe ref void* StaticFields { get; }
        ref uint StaticFieldsSize { get; }
        unsafe ref Il2CppMethodInfo** Methods { get; }
        unsafe ref Il2CppClass** ImplementedInterfaces { get; }
        unsafe ref Il2CppRuntimeInterfaceOffsetPair* InterfaceOffsets { get; }
        unsafe ref Il2CppRuntimeInterfaceData* Interfaces { get; }
        unsafe ref Il2CppClass** TypeHierarchy { get; }
        bool ValueType { get; set; }
        bool Initialized { get; set; }
        bool EnumType { get; set; }
        bool IsGeneric { get; set; }
        bool HasReferences { get; set; }
        bool SizeInited { get; set; }
        bool HasFinalize { get; set; }
        bool IsVtableInitialized { get; set; }
        bool InitializedAndNoError { get; set; }
    }
}
