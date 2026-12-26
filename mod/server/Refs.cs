// Только объявления, как и в `mod/Refs.cs`: заготовка библиотеки
// XUnity.AutoTranslator 5.6.4. В игре вместо неё работает настоящая.
#pragma warning disable CS0626, CS0649, CS0067
using System;
using System.Collections;
[assembly: System.Reflection.AssemblyVersion("5.6.4.0")]
namespace XUnity.AutoTranslator.Plugin.Core
{
    public class TranslationResult { }
    public interface ITranslator
    {
        void TranslateAsync(string untranslatedText, Action<TranslationResult> onCompleted);
    }
    public static class AutoTranslator { public static ITranslator Default { get { return null; } } }
}
namespace XUnity.AutoTranslator.Plugin.Core.Endpoints
{
    public interface ITranslateEndpoint
    {
        string Id { get; }
        string FriendlyName { get; }
        int MaxConcurrency { get; }
        int MaxTranslationsPerRequest { get; }
        void Initialize(IInitializationContext context);
        IEnumerator Translate(ITranslationContext context);
    }
    public interface IInitializationContext
    {
        T GetOrCreateSetting<T>(string section, string key, T defaultValue);
        void DisableSpamChecks();
        void SetTranslationDelay(float delayInSeconds);
    }
    public interface ITranslationContextBase
    {
        string UntranslatedText { get; }
        void Fail(string reason);
    }
    public interface ITranslationContext : ITranslationContextBase
    {
        void Complete(string translatedText);
    }
}
