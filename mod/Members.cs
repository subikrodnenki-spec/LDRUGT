// Свойства надписей по имени, а не прямо в коде. В разных играх они разные:
// зависят от версии Unity, а при сборке IL2CPP из игры ещё и выбрасывается всё,
// чем она не пользуется. Если чего-то нет, пропадёт одна проверка, а не всё.
using System;
using System.Collections.Generic;
using System.Reflection;
using Object = UnityEngine.Object;

namespace Ugt
{
    internal static class Members
    {
        private const BindingFlags Public = BindingFlags.Public | BindingFlags.Instance;
        private static readonly Dictionary<Type, Dictionary<string, PropertyInfo>> Known =
            new Dictionary<Type, Dictionary<string, PropertyInfo>>();
        private static readonly Dictionary<string, Type> Classes = new Dictionary<string, Type>();

        public static object Get(object owner, string name)
        {
            if (owner == null) return null;
            var property = Find(owner.GetType(), name);
            if (property != null) return property.CanRead ? property.GetValue(owner, null) : null;
            var field = owner.GetType().GetField(name, Public);
            return field == null ? null : field.GetValue(owner);
        }

        public static bool Set(object owner, string name, object value)
        {
            var property = Find(owner.GetType(), name);
            if (property == null || !property.CanWrite) return false;
            property.SetValue(owner, value, null);
            return true;
        }

        /// Число или `other`, если такого свойства в игре не осталось.
        public static float Number(object owner, string name, float other)
        {
            var value = Get(owner, name);
            if (value is float) return (float)value;
            return value is int ? (int)value : other;
        }

        public static bool Is(object owner, string name)
        {
            var value = Get(owner, name);
            return value is bool && (bool)value;
        }

        public static Type Class(string name)
        {
            Type found;
            if (Classes.TryGetValue(name, out found)) return found;
            try
            {
                found = Type.GetType(name, false);
            }
            catch (Exception)
            {
                found = null;
            }
            Classes[name] = found;
            return found;
        }

        /// Есть ли рядом часть интерфейса с таким классом. Поиск по имени класса
        /// в новых играх на IL2CPP не работает: игра его выбросила.
        public static bool Has(UnityEngine.Component owner, string name)
        {
            var type = Class("UnityEngine.UI." + name + ", UnityEngine.UI");
            if (type == null) return false;
#if IL2CPP
            return owner.GetComponent(Il2CppInterop.Runtime.Il2CppType.From(type)) != null;
#else
            return owner.GetComponent(type) != null;
#endif
        }

#if IL2CPP
        /// Тот же объект, но со всеми свойствами своего настоящего класса.
        public static object Exact(Object source)
        {
            var kind = source.GetIl2CppType();
            var name = kind == null ? null : kind.AssemblyQualifiedName;
            var type = name == null ? null : Class(name.Split(new[] { ", Version" }, StringSplitOptions.None)[0]);
            return type == null ? source : Wrap(source, type);
        }

        public static object Wrap(Object source, Type type)
        {
            return type.IsInstanceOfType(source) ? source : Activator.CreateInstance(type, source.Pointer);
        }

#endif
        private static PropertyInfo Find(Type type, string name)
        {
            Dictionary<string, PropertyInfo> properties;
            if (!Known.TryGetValue(type, out properties)) Known[type] = properties = new Dictionary<string, PropertyInfo>();
            PropertyInfo found;
            if (properties.TryGetValue(name, out found)) return found;
            for (var owner = type; owner != null && found == null; owner = owner.BaseType)
                found = owner.GetProperty(name, Public | BindingFlags.DeclaredOnly);
            properties[name] = found;
            return found;
        }
    }
}
